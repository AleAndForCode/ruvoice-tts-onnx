mod assets;
mod error;
mod latin_words;
mod normalize;
mod number_words;
mod numbers;
mod prosody;
mod punctuation;
mod replacements;
mod segments;
mod stress;

use std::{
    env, fs,
    io::{self, BufWriter, Read, Write},
    path::Path,
    process::ExitCode,
};

use serde::Serialize;

use crate::{
    assets::{Models, compile_dictionary, dictionary, map},
    error::{Error, Result},
    normalize::Normalizer,
    prosody::Prosody,
    replacements::Replacements,
    segments::segments,
    stress::{Inference, Stress},
};

#[derive(Serialize)]
struct Start {
    speaker: i64,
    lead_in: u32,
}

#[derive(Serialize)]
struct Pause {
    pause: u32,
}

fn emit(output: &mut impl Write, item: &impl Serialize) -> Result<()> {
    serde_json::to_writer(&mut *output, item)?;
    Ok(output.write_all(b"\n")?)
}

fn plan(
    assets: &Path,
    voice: &str,
    engine: &Path,
    model_directory: &Path,
    threads: &str,
    output: &mut impl Write,
) -> Result<()> {
    let stress_bin = map(&assets.join("silero/stress.bin"))?;
    let models = Models::parse(&stress_bin)?;
    let header = &models.header;
    let speaker = header
        .speakers
        .get(voice)
        .copied()
        .ok_or_else(|| Error::Voice(voice.to_owned()))?;
    let voice_base = header.bases.get(voice).map_or(voice, String::as_str);

    let mut text = String::new();
    let _bytes = io::stdin().lock().read_to_string(&mut text)?;
    if text.trim().is_empty() {
        Err(Error::EmptyInput)?;
    }

    let morphology = map(&assets.join("morph.bin"))?;
    let stress_dictionary = map(&assets.join("silero/stress-dict.bin"))?;
    let stress_table = dictionary(&stress_dictionary)?;
    let replacement_rules = fs::read_to_string(assets.join("replace-system.txt"))?;
    let hard_e = fs::read_to_string(assets.join("hard_e.txt"))?;
    let emoji = fs::read_to_string(assets.join("emoji_ru.tsv"))?;
    let symbols = fs::read_to_string(assets.join("symbols_ru.tsv"))?;
    let allowed = header
        .symbols
        .get(3..)
        .ok_or(Error::Dictionary("missing model alphabet"))?;
    let normalizer = Normalizer::new(&morphology, allowed, &emoji, &symbols)?;
    let replacements = Replacements::new(&replacement_rules)?;
    let segments = segments(&text, &normalizer, &replacements)?;
    drop(text);
    drop(replacements);
    let stress = Stress::new(&models, stress_table, &hard_e)?;
    let prosody = Prosody::new(header)?;

    Inference::with_process(engine, model_directory, threads, |inference| {
        emit(
            output,
            &Start {
                speaker,
                lead_in: 300,
            },
        )?;
        let count = segments
            .into_iter()
            .try_fold(0_usize, |count, segment| -> Result<_> {
                let marked = prosody.parse(&segment.text, &morphology)?;
                let prepared = normalizer.prepare(&marked.text)?;
                if prepared
                    .chars()
                    .all(|letter| letter == '+' || !header.alphabet.contains(letter))
                {
                    if segment.pause > 0 {
                        emit(
                            output,
                            &Pause {
                                pause: segment.pause,
                            },
                        )?
                    }
                    Ok(count)
                } else {
                    let accented = stress.apply(&prepared, &marked.text, &morphology, inference)?;
                    let (spoken, end_dot) = stress.finish(&accented, voice_base)?;
                    let model = stress.for_model(&spoken)?;
                    emit(
                        output,
                        &prosody.speech(&marked, &spoken, &model, segment.pause, end_dot),
                    )?;
                    Ok(count + 1)
                }
            })?;
        if count == 0 {
            Err(Error::Unspeakable)
        } else {
            Ok(())
        }
    })?;
    Ok(output.flush()?)
}

fn run() -> Result<()> {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    match args.as_slice() {
        [operation, input, output] if operation == "--compile-stress" => {
            let source = fs::read_to_string(input)?;
            let mut writer = BufWriter::new(fs::File::create(output)?);
            compile_dictionary(&source, &mut writer)?;
            Ok(writer.flush()?)
        }
        [assets, command] if command == "--list-voices" => {
            let binary = map(&Path::new(assets).join("silero/stress.bin"))?;
            let models = Models::parse(&binary)?;
            let mut output = io::stdout().lock();
            Ok(models
                .header
                .speakers
                .keys()
                .try_for_each(|name| writeln!(output, "{name}"))?)
        }
        [assets, voice, engine, models, threads] => {
            let voice_name = voice.to_str().ok_or(Error::Arguments)?;
            let thread_count = threads.to_str().ok_or(Error::Arguments)?;
            plan(
                Path::new(assets),
                voice_name,
                Path::new(engine),
                Path::new(models),
                thread_count,
                &mut BufWriter::new(io::stdout().lock()),
            )
        }
        _ => Err(Error::Arguments),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ruvoice-prepare: {error}");
            ExitCode::FAILURE
        }
    }
}
