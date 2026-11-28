use std::{
    env, fs,
    io::{Read, pipe},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use serde::Deserialize;

use super::{CLI, Fixture, TestError, invoke};

const VOICES: [(&str, i64); 22] = [
    ("aidar", 0),
    ("anyanov", 6),
    ("baya", 1),
    ("boris", 16),
    ("chulsky", 5),
    ("dmitri", 17),
    ("eugene", 3),
    ("grinberg", 9),
    ("ilya", 20),
    ("ivan", 15),
    ("kazbek", 8),
    ("kseniya", 2),
    ("oleg", 14),
    ("olga", 21),
    ("pavel", 13),
    ("ponomarenko", 11),
    ("ruslan", 12),
    ("solokha", 10),
    ("tovarisch", 7),
    ("wp_gk_tramrunner", 18),
    ("wp_muratov", 19),
    ("xenia", 4),
];
const GREETING: &str = "Привет, мир!";
const RUSSIAN: &str = include_str!("../fixtures/russian.jsonl");
const WAV_BYTES_PER_SECOND: u32 = 96_000;

#[derive(Debug, Deserialize, PartialEq)]
#[serde(untagged)]
enum PlanRow {
    Start(Start),
    Speech(Speech),
    Silence(Silence),
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Start {
    speaker: i64,
    lead_in: u32,
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Speech {
    pause: u32,
    seq: Vec<i64>,
    rates: Vec<f64>,
    pitches: Vec<f64>,
    type_ids: Vec<i64>,
    focus: Vec<i64>,
    overrides: Vec<i64>,
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Silence {
    pause: u32,
}

struct ReferenceRuntime {
    runtime: PathBuf,
    engine: PathBuf,
    models: PathBuf,
}

impl ReferenceRuntime {
    fn load() -> Result<Self, TestError> {
        Ok(Self {
            runtime: env::var("RUVOICE_REFERENCE_RUNTIME")?.into(),
            engine: env::var("RUVOICE_REFERENCE_ENGINE")?.into(),
            models: env::var("RUVOICE_REFERENCE_MODELS")?.into(),
        })
    }

    fn executable(&self) -> PathBuf {
        self.runtime.join("bin/ruvoice-tts")
    }

    fn prepare(&self, voice: &str, text: &str) -> Result<Vec<PlanRow>, TestError> {
        let output = invoke(
            Command::new(CLI)
                .arg(self.runtime.join("share/ruvoice"))
                .arg(voice)
                .arg(&self.engine)
                .arg(&self.models)
                .arg("1"),
            text.as_bytes(),
        )?;
        assert!(
            output.status.success(),
            "{voice}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        json_lines(&output.stdout)
    }
}

fn json_lines(bytes: &[u8]) -> Result<Vec<PlanRow>, TestError> {
    Ok(bytes
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
        .map(serde_json::from_slice)
        .collect::<Result<_, _>>()?)
}

#[test]
#[ignore = "requires the packaged runtime, engine, and models from the Nix reference check"]
fn matches_reference_plans_and_synthesizes_long_text() -> Result<(), TestError> {
    let runtime = ReferenceRuntime::load()?;
    let names = Command::new(runtime.executable())
        .arg("--list-voices")
        .output()?;
    assert!(names.status.success(), "{names:?}");
    let expected_names = VOICES
        .iter()
        .map(|&(voice, _)| voice)
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    assert_eq!(names.stdout, expected_names.as_bytes());

    VOICES.into_iter().try_for_each(|(voice, speaker)| {
        let prepared = runtime.prepare(voice, GREETING)?;
        assert_eq!(
            prepared.first(),
            Some(&PlanRow::Start(Start {
                speaker,
                lead_in: 300,
            })),
            "{voice}"
        );
        assert!(prepared.iter().any(|row| matches!(row, PlanRow::Speech(_))));
        Ok::<(), TestError>(())
    })?;

    let count = RUSSIAN.lines().try_fold(0, |count, line| {
        let (text, expected): (String, Vec<PlanRow>) = serde_json::from_str(line)?;
        assert_eq!(runtime.prepare("xenia", &text)?, expected, "{text}");
        Ok::<_, TestError>(count + 1)
    })?;

    check_wav_output(&runtime)?;
    println!(
        "Verified {} voices and matched the Kotlin plans for {count} Russian inputs.",
        VOICES.len()
    );
    Ok(())
}

#[test]
#[ignore = "requires the packaged runtime from the Nix reference check"]
fn streams_raw_pcm_and_rejects_invalid_output() -> Result<(), TestError> {
    let runtime = ReferenceRuntime::load()?;
    let fixture = Fixture::new("raw")?;
    let text = GREETING.as_bytes();
    let wav = fixture.0.join("speech.wav");
    let wave_output = invoke(
        Command::new(runtime.executable()).arg("--output").arg(&wav),
        text,
    )?;
    assert!(wave_output.status.success(), "{wave_output:?}");

    let raw = invoke(Command::new(runtime.executable()).arg("--output-raw"), text)?;
    assert!(
        raw.status.success(),
        "{}",
        String::from_utf8_lossy(&raw.stderr)
    );
    let wave = fs::read(wav)?;
    let payload = wave.get(44..).ok_or(TestError::Wave)?;
    assert!(raw.stdout.iter().any(|&byte| byte != 0));
    assert!(
        raw.stdout == payload,
        "Raw PCM differs from the WAV payload"
    );

    let conflicting = [
        ["--output", "unused.wav", "--output-raw"],
        ["--output-raw", "--output", "unused.wav"],
    ];
    conflicting.into_iter().try_for_each(|args| {
        let rejected = Command::new(runtime.executable())
            .args(args)
            .stdin(Stdio::null())
            .output()?;
        assert_eq!(rejected.status.code(), Some(2));
        assert_eq!(rejected.stdout, b"");
        assert!(String::from_utf8_lossy(&rejected.stderr).contains("Choose one"));
        Ok::<_, TestError>(())
    })?;

    [b" \n".as_slice(), b"\xff".as_slice()]
        .into_iter()
        .try_for_each(|input| {
            let rejected = invoke(
                Command::new(runtime.executable()).arg("--output-raw"),
                input,
            )?;
            assert!(!rejected.status.success());
            assert_eq!(rejected.stdout, b"");
            Ok::<_, TestError>(())
        })?;

    let input_file = fixture.write("speech.txt", text)?;
    let (reader, writer) = pipe()?;
    drop(reader);
    let closed = Command::new(runtime.executable())
        .arg("--output-raw")
        .stdin(fs::File::open(input_file)?)
        .stdout(writer)
        .output()?;
    assert_eq!(closed.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&closed.stderr).contains("Could not write raw PCM"));
    Ok(())
}

fn check_wav_output(runtime: &ReferenceRuntime) -> Result<(), TestError> {
    let fixture = Fixture::new("reference")?;
    let audio = fixture.0.join("speech.wav");
    let mut command = Command::new(runtime.executable());
    let _command = command
        .args(["--voice", "xenia", "--threads", "1", "--output"])
        .arg(&audio);
    let text =
        "На рассвете над рекой рассеялся туман. Солнце осветило берега, а в лесу запели птицы.\n"
            .repeat(20);
    let output = invoke(&mut command, text.as_bytes())?;
    assert!(output.status.success(), "{output:?}");

    let original_size = check_wav(&audio)?;
    [" ", "∰"].into_iter().try_for_each(|input| {
        assert!(
            !invoke(&mut command, input.as_bytes())?.status.success(),
            "{input:?}"
        );
        assert_eq!(fs::metadata(&audio)?.len(), original_size);
        Ok::<(), TestError>(())
    })?;

    let missing = fixture.0.join("missing/speech.wav");
    assert!(
        !invoke(
            Command::new(runtime.executable())
                .arg("--output")
                .arg(&missing),
            "Привет!".as_bytes(),
        )?
        .status
        .success()
    );
    assert!(!missing.exists());
    Ok(())
}

fn check_wav(path: &Path) -> Result<u64, TestError> {
    let mut file = fs::File::open(path)?;
    let size = file.metadata()?.len();
    let mut header = [0_u8; 44];
    file.read_exact(&mut header)?;
    assert_eq!(header.get(..4), Some(b"RIFF".as_slice()));
    assert_eq!(
        header.get(8..40),
        Some(b"WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\xbb\0\0\0\x77\x01\0\x02\0\x10\0data".as_slice())
    );
    let data_size = u32::from_le_bytes(header.last_chunk().copied().ok_or(TestError::Wave)?);
    assert_eq!(u64::from(data_size) + 44, size);
    assert!((115 * WAV_BYTES_PER_SECOND..=125 * WAV_BYTES_PER_SECOND).contains(&data_size));
    let mut start = Vec::new();
    let _read = file
        .take(u64::from(2 * WAV_BYTES_PER_SECOND))
        .read_to_end(&mut start)?;
    assert!(start.iter().any(|&byte| byte != 0));
    println!(
        "Synthesized {:.2} s of audio.",
        f64::from(data_size) / f64::from(WAV_BYTES_PER_SECOND)
    );
    Ok(size)
}
