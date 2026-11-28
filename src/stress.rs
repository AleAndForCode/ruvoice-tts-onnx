use std::{
    io::{BufRead, BufReader, BufWriter, Write},
    path::Path,
    process::{ChildStdin, ChildStdout, Command, Stdio},
};

use regex::Regex;
use serde::{Serialize, de::DeserializeOwned};

use crate::{
    assets::{Models, Table, morph_tags},
    error::{Error, Result},
    punctuation::rewrite,
    replacements::dictionary_line,
};

const VOWELS: &str = "аоуыэиеяёю";
const PREFIXES: [&str; 3] = ["во", "по", "из"];

pub struct Inference {
    requests: BufWriter<ChildStdin>,
    responses: BufReader<ChildStdout>,
}

#[derive(Clone, Copy, Serialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Request<'a> {
    Accentor {
        words: &'a [&'a str],
    },
    Homo {
        ids: &'a [Vec<i64>],
        starts: &'a [i64],
        ends: &'a [i64],
        padding: i64,
    },
}

type Probabilities = (Vec<Vec<f32>>, Vec<Vec<f32>>);

impl Inference {
    pub fn with_process<T>(
        engine: &Path,
        models: &Path,
        threads: &str,
        prepare: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let mut child = Command::new(engine)
            .arg("stress")
            .arg(models)
            .arg(threads)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let prepared = match (child.stdin.take(), child.stdout.take()) {
            (Some(stdin), Some(stdout)) => prepare(&mut Self {
                requests: BufWriter::new(stdin),
                responses: BufReader::new(stdout),
            }),
            _ => Err(Error::StressResponse("both pipes")),
        };
        let status = child.wait()?;
        let output = prepared?;
        if status.success() {
            Ok(output)
        } else {
            Err(Error::StressExit(status))
        }
    }

    fn ask<T: DeserializeOwned>(&mut self, request: Request<'_>) -> Result<T> {
        serde_json::to_writer(&mut self.requests, &request)?;
        self.requests.write_all(b"\n")?;
        self.requests.flush()?;
        let mut line = String::new();
        if self.responses.read_line(&mut line)? == 0 {
            Err(Error::StressResponse("a JSON response"))?;
        }
        Ok(serde_json::from_str(&line)?)
    }
}

pub struct Stress<'a> {
    models: &'a Models<'a>,
    dict: Table<'a>,
    hard_e: Vec<(&'a str, &'a str)>,
    word: Regex,
    compound: Regex,
    separators: Regex,
    cyrillic: Regex,
    context_extra: Regex,
    punctuation: Regex,
    oxytone: Regex,
    stretch: [fancy_regex::Regex; 3],
    prefix: fancy_regex::Regex,
    onset: Regex,
    ya: fancy_regex::Regex,
    ka: fancy_regex::Regex,
}

impl<'a> Stress<'a> {
    pub fn new(models: &'a Models<'a>, dict: Table<'a>, hard_e: &'a str) -> Result<Self> {
        let mut entries = hard_e
            .lines()
            .filter_map(dictionary_line)
            .collect::<Vec<_>>();
        entries.sort_by_key(|(key, _)| std::cmp::Reverse(key.len()));
        Ok(Self {
            models,
            dict,
            hard_e: entries,
            word: Regex::new(r"[а-яё+]+")?,
            compound: Regex::new(r"[а-яё+]+(?:-[а-яё+]+)*")?,
            separators: Regex::new(r#"([\s\u{001C}-\u{001F}.,!?;:<>=()/\\«»„“”"'‘’‹›]+)"#)?,
            cyrillic: Regex::new(r"[^а-яё]")?,
            context_extra: Regex::new(r"[^a-zA-Zа-яА-ЯёЁ0-9\s\p{Z}.!?,\-]")?,
            punctuation: Regex::new(r"[.,!?]|-{2,}")?,
            oxytone: Regex::new(r"[аеёиоуыэюяієї]\S*\+[аеёиоуыэюяієї][^\sаеёиоуыэюяієї]*$")?,
            stretch: [
                fancy_regex::Regex::new(
                    r"^([^\p{L}]*[бвгґджзйклмнпрстфхцчшщў]{1,2}\+?)([аеёиоуыэюяієї])(?=[.!?…][^\p{L}]*$)",
                )?,
                fancy_regex::Regex::new(r"^([^\p{L}]*\+?)([аиоуыэі])(?=(?:\.\.|[!?…])[^\p{L}]*$)")?,
                fancy_regex::Regex::new(r"(?<![\p{L}+])(см\+)(и)(?=[.!?…][^\p{L}]*$)")?,
            ],
            prefix: fancy_regex::Regex::new(r"(?<![а-яё+])(во|по|из)-(?=[а-яё])")?,
            onset: Regex::new(r"^[бвгджзйклмнпрстфхцчшщ] ?[бвгджзйклмнпрстфхцчшщ]")?,
            ya: fancy_regex::Regex::new(r"^\+я(?!\p{L})")?,
            ka: fancy_regex::Regex::new(r"([а-яё+]+)-к\+а(?![а-яё+-])")?,
        })
    }

    pub fn apply(
        &self,
        text: &str,
        source: &str,
        morph: &[u8],
        engine: &mut Inference,
    ) -> Result<String> {
        let grammar = self.grammar(text, source, morph);
        let homographs = self.homographs(&grammar, engine)?;
        let accented = self.accentor(&homographs, engine)?;
        let dictionary = self.dictionary(&accented, text);
        let fused = rewrite(&self.ka, &dictionary, |captures| {
            let prefix = &captures[1];
            if [
                "а", "бэ", "бе", "вэ", "ве", "гэ", "ге", "дэ", "де", "жэ", "зэ", "зе", "ка", "ха",
                "эль", "эл", "эм", "эн", "о", "пэ", "пе", "эр", "эс", "тэ", "те", "у", "эф", "цэ",
                "че", "ша", "ща", "ы", "э", "ю", "я",
            ]
            .contains(&prefix.replace('+', "").as_str())
            {
                captures[0].to_owned()
            } else {
                format!("{prefix}ка")
            }
        })?;
        Ok(self
            .word
            .replace_all(&fused, |word: &regex::Captures<'_>| self.harden(&word[0]))
            .into_owned())
    }

    fn harden(&self, word: &str) -> String {
        let bare = word.replace('+', "");
        let changed = self.hard_e.iter().find_map(|(key, reading)| {
            if let Some(stem) = key.strip_suffix('*') {
                bare.strip_prefix(stem)
                    .map(|rest| format!("{}{rest}", reading.trim_end_matches('*')))
            } else {
                (bare == *key).then(|| (*reading).to_owned())
            }
        });
        changed
            .filter(|result| result.chars().count() == bare.chars().count())
            .map_or_else(
                || word.to_owned(),
                |result| {
                    let mut letters = result.chars();
                    word.chars()
                        .filter_map(|letter| {
                            if letter == '+' {
                                Some(letter)
                            } else {
                                letters.next()
                            }
                        })
                        .collect()
                },
            )
    }

    fn grammar(&self, text: &str, source: &str, morph: &[u8]) -> String {
        let original = source
            .split(|letter: char| !letter.is_alphabetic())
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>();
        let mut previous = "";
        let mut last_end = 0;
        let mut source_at = 0;
        self.compound
            .replace_all(text, |captures: &regex::Captures<'_>| {
                captures.get(0).map_or_else(String::new, |matched| {
                    let word = text.get(matched.range()).unwrap_or_default();
                    let adjacent = text
                        .get(last_end..matched.start())
                        .is_some_and(|gap| gap.chars().all(char::is_whitespace));
                    let surname = match word {
                        "волков" => Some("в+олков"),
                        "рогов" => Some("р+огов"),
                        "жуков" => Some("ж+уков"),
                        "котов" => Some("к+отов"),
                        "носов" => Some("н+осов"),
                        "зубов" => Some("з+убов"),
                        "сомов" => Some("с+омов"),
                        _ => None,
                    };
                    let capitalized = original.get(source_at).is_some_and(|raw| {
                        raw.to_lowercase() == word
                            && raw.chars().next().is_some_and(char::is_uppercase)
                    });
                    let reading = if adjacent && last_end > 0 && capitalized && surname.is_some() {
                        surname
                    } else if !adjacent || word.contains('+') {
                        None
                    } else if [
                        "с",
                        "со",
                        "из",
                        "изо",
                        "от",
                        "ото",
                        "у",
                        "до",
                        "без",
                        "безо",
                        "для",
                        "около",
                        "вдоль",
                        "возле",
                        "мимо",
                        "после",
                        "кроме",
                        "вокруг",
                        "против",
                        "среди",
                        "из-за",
                        "из-под",
                        "ради",
                        "вместо",
                        "подле",
                        "близ",
                        "накануне",
                        "вне",
                        "насчёт",
                        "насчет",
                        "ввиду",
                        "вследствие",
                        "позади",
                        "впереди",
                        "посреди",
                        "сверх",
                        "свыше",
                        "внутри",
                        "внутрь",
                        "вроде",
                        "поперёк",
                        "поперек",
                        "два",
                        "две",
                        "три",
                        "четыре",
                        "полтора",
                        "полторы",
                        "нет",
                    ]
                    .contains(&previous)
                    {
                        self.models
                            .grammar
                            .grammar(word, "g")
                            .or_else(|| self.models.grammar.grammar(word, "n"))
                    } else if [
                        "мало",
                        "много",
                        "немного",
                        "немало",
                        "больше",
                        "меньше",
                        "достаточно",
                        "сколько",
                        "столько",
                        "полно",
                        "часть",
                        "половину",
                        "половина",
                    ]
                    .contains(&previous)
                        || (morph_tags(morph, previous) & 2 != 0
                            && (previous.ends_with("ого") || previous.ends_with("его")))
                    {
                        self.models.grammar.grammar(word, "g")
                    } else if [
                        "в",
                        "во",
                        "на",
                        "за",
                        "под",
                        "подо",
                        "через",
                        "про",
                        "сквозь",
                        "о",
                        "об",
                        "обо",
                        "по",
                        "при",
                        "к",
                        "ко",
                        "над",
                        "надо",
                        "перед",
                        "передо",
                        "между",
                        "меж",
                    ]
                    .contains(&previous)
                    {
                        let grammar = self.models.grammar;
                        let locative = ["в", "во", "на", "при"].contains(&previous);
                        let plural = grammar.grammar(word, "p");
                        let genitive = grammar.grammar(word, "g");
                        if locative && let Some(locative_reading) = grammar.grammar(word, "l") {
                            Some(locative_reading)
                        } else if matches!(previous, "в" | "во")
                            && genitive.is_some()
                            && plural.is_none()
                        {
                            None
                        } else {
                            plural.or(genitive).or_else(|| {
                                if locative && self.models.homographs.get(word).is_some() {
                                    None
                                } else {
                                    grammar.grammar(word, "n")
                                }
                            })
                        }
                    } else if ["я", "ты", "он", "она", "оно", "мы", "вы", "они"].contains(&previous)
                    {
                        self.models.grammar.grammar(word, "v")
                    } else {
                        None
                    };
                    previous = word;
                    last_end = matched.end();
                    source_at += word.split('-').count();
                    reading.unwrap_or(word).to_owned()
                })
            })
            .into_owned()
    }

    fn clean_context(&self, input: &str, start: bool) -> String {
        let stripped = self.context_extra.replace_all(input, "");
        let spaced = stripped.split_whitespace().collect::<Vec<_>>().join(" ");
        let trimmed = self
            .punctuation
            .replace_all(&spaced, |captures: &regex::Captures<'_>| {
                let mark = &captures[0];
                if mark.starts_with("--") {
                    " - ".to_owned()
                } else {
                    format!("{mark} ")
                }
            });
        let compact = trimmed
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .replace(" .", ".")
            .replace(" ,", ",")
            .replace(" !", "!")
            .replace(" ?", "?");
        if start {
            let initial = compact.trim_start_matches([' ', '.', ',', '!', '?', '-']);
            let cased = initial
                .chars()
                .take(1)
                .flat_map(char::to_uppercase)
                .chain(initial.chars().skip(1).flat_map(char::to_lowercase))
                .collect::<String>();
            let offset = cased
                .char_indices()
                .rev()
                .nth(149)
                .map_or(0, |(index, _)| index);
            cased.get(offset..).unwrap_or_default().to_owned()
        } else {
            let mut cased = compact
                .chars()
                .take(1)
                .chain(compact.chars().skip(1).flat_map(char::to_lowercase))
                .collect::<String>();
            if !cased.is_empty() && !cased.ends_with(['.', '!', '?']) {
                cased.push('.');
            }
            cased.chars().take(150).collect()
        }
    }

    fn encode(&self, context: &str) -> Vec<i64> {
        let bert = &self.models.header.bert;
        let punctuation = |letter: char| letter.is_ascii_punctuation();
        std::iter::once(bert.cls)
            .chain(context.split_whitespace().flat_map(|token| {
                match token {
                    "[HOMO]" => vec![bert.homo_start],
                    "[/HOMO]" => vec![bert.homo_end],
                    _ => token
                        .split_inclusive(punctuation)
                        .flat_map(|part| {
                            let suffix = part
                                .chars()
                                .next_back()
                                .filter(|&letter| punctuation(letter));
                            let lexical = suffix
                                .map_or(part, |letter| part.strip_suffix(letter).unwrap_or(part));
                            self.wordpiece(lexical)
                                .into_iter()
                                .chain(suffix.map(|letter| {
                                    self.models
                                        .vocabulary
                                        .integer(&letter.to_string())
                                        .unwrap_or(bert.unk)
                                }))
                        })
                        .collect(),
                }
            }))
            .chain(std::iter::once(bert.sep))
            .collect()
    }

    fn wordpiece(&self, word: &str) -> Vec<i64> {
        fn push_parts(
            word: &str,
            vocabulary: Table<'_>,
            initial: bool,
            parts: &mut Vec<i64>,
        ) -> Option<()> {
            if word.is_empty() {
                Some(())
            } else {
                let (end, id) = std::iter::once(word.len())
                    .chain(word.char_indices().map(|(index, _)| index).rev())
                    .filter(|&index| index > 0)
                    .find_map(|index| {
                        let head = word.get(..index)?;
                        if initial {
                            vocabulary.integer(head)
                        } else {
                            vocabulary.integer(&format!("##{head}"))
                        }
                        .map(|id| (index, id))
                    })?;
                parts.push(id);
                push_parts(word.get(end..)?, vocabulary, false, parts)
            }
        }
        let mut parts = Vec::new();
        if word.chars().count() <= 100
            && push_parts(word, self.models.vocabulary, true, &mut parts).is_some()
        {
            parts
        } else {
            vec![self.models.header.bert.unk]
        }
    }

    fn homographs(&self, text: &str, engine: &mut Inference) -> Result<String> {
        enum Reading<'a> {
            Phrase(&'a str),
            Neural([&'a str; 2], Vec<i64>),
        }
        let hits = self
            .word
            .find_iter(text)
            .filter_map(|found| {
                let word = found.as_str();
                let phrases = self.models.phrases.phrases(word);
                let choices = self.models.homographs.variants(word);
                (phrases.is_some() || choices.is_some()).then_some(())?;
                let marked = format!(
                    "{} [HOMO] {word} [/HOMO] {}",
                    self.clean_context(text.get(..found.start())?, true),
                    self.clean_context(text.get(found.end()..)?, false)
                );
                let matched = phrases.into_iter().flatten().find_map(|[phrase, variant]| {
                    let tagged = phrase
                        .replace(word, &format!("[HOMO] {word} [/HOMO]"))
                        .to_lowercase();
                    let lower = marked.to_lowercase();
                    lower
                        .match_indices(tagged.trim())
                        .any(|(start, found_text)| {
                            let boundary = |letter: char| {
                                letter == '-' || ('а'..='я').contains(&letter) || letter == 'ё'
                            };
                            !lower
                                .get(..start)
                                .and_then(|part| part.chars().next_back())
                                .is_some_and(boundary)
                                && !lower
                                    .get(start + found_text.len()..)
                                    .and_then(|part| part.chars().next())
                                    .is_some_and(boundary)
                        })
                        .then_some(variant)
                });
                if let Some(variant) = matched {
                    Some((found, Reading::Phrase(variant)))
                } else {
                    let mut variants: [&str; 2] = choices?.try_into().ok()?;
                    variants.sort_unstable();
                    Some((found, Reading::Neural(variants, self.encode(marked.trim()))))
                }
            })
            .collect::<Vec<_>>();
        let ids = hits
            .iter()
            .filter_map(|(_, reading)| match reading {
                Reading::Phrase(_) => None,
                Reading::Neural(_, row) => Some(row.clone()),
            })
            .collect::<Vec<_>>();
        let probabilities = if ids.is_empty() {
            Vec::new()
        } else {
            let bert = &self.models.header.bert;
            let positions = |marker| {
                ids.iter()
                    .map(|row| {
                        let position = row
                            .iter()
                            .position(|&id| id == marker)
                            .ok_or(Error::StressResponse("a homograph marker"))?;
                        Ok(i64::try_from(position)?)
                    })
                    .collect::<Result<Vec<_>>>()
            };
            engine.ask::<Vec<f32>>(Request::Homo {
                starts: &positions(bert.homo_start)?,
                ends: &positions(bert.homo_end)?,
                ids: &ids,
                padding: bert.pad,
            })?
        };
        let mut scores = probabilities.into_iter();
        let (mut output, end) = hits.into_iter().try_fold(
            (String::new(), 0),
            |(mut output, offset), (found, reading)| {
                let variant = match reading {
                    Reading::Phrase(variant) => variant,
                    Reading::Neural([first, second], _) => {
                        if scores
                            .next()
                            .ok_or(Error::StressResponse("a homograph probability"))?
                            > 0.5
                        {
                            second
                        } else {
                            first
                        }
                    }
                };
                output.push_str(
                    text.get(offset..found.start())
                        .ok_or(Error::Dictionary("invalid word boundary"))?,
                );
                output.push_str(variant);
                Ok::<_, Error>((output, found.end()))
            },
        )?;
        output.push_str(
            text.get(end..)
                .ok_or(Error::Dictionary("invalid sentence end"))?,
        );
        Ok(output)
    }

    fn accentor(&self, text: &str, engine: &mut Inference) -> Result<String> {
        let mut offset = 0;
        let split = self
            .separators
            .find_iter(text)
            .flat_map(|found| {
                let parts = [
                    text.get(offset..found.start()).unwrap_or_default(),
                    found.as_str(),
                ];
                offset = found.end();
                parts
            })
            .collect::<Vec<_>>();
        let words = split
            .into_iter()
            .chain(text.get(offset..))
            .flat_map(|unit| {
                unit.split_inclusive('-').map(|part| {
                    let clean = self.cyrillic.replace_all(part, "");
                    let skip = part
                        .strip_suffix('-')
                        .is_some_and(|prefix| PREFIXES.contains(&prefix))
                        || part == "то" && unit.ends_with("-то");
                    (part, clean, skip)
                })
            })
            .collect::<Vec<_>>();
        let batch = words
            .iter()
            .filter_map(|(_, clean, skip)| (!skip && !clean.is_empty()).then_some(clean.as_ref()))
            .collect::<Vec<_>>();
        let (stress, yo): Probabilities = if batch.is_empty() {
            (Vec::new(), Vec::new())
        } else {
            engine.ask(Request::Accentor { words: &batch })?
        };
        let mut predictions = stress.into_iter().zip(yo);
        words.into_iter().try_fold(
            String::with_capacity(text.len()),
            |mut output, (raw, clean, skip)| {
                if skip || clean.is_empty() {
                    output.push_str(raw);
                } else {
                    let (stress_scores, yo_scores) = predictions
                        .next()
                        .ok_or(Error::StressResponse("an accentor prediction"))?;
                    output.push_str(&self.accent_word(raw, &clean, &stress_scores, &yo_scores));
                }
                Ok(output)
            },
        )
    }

    fn accent_word(&self, raw: &str, clean: &str, stress: &[f32], yo: &[f32]) -> String {
        let preset = raw.contains('+');
        let listed = self.dict.get(clean).is_some();
        let restored = if preset || raw.contains('ё') || listed {
            raw.to_owned()
        } else {
            let bare = raw.trim_end_matches('-');
            self.models.yo.restore_yo(bare).map_or_else(
                || raw.to_owned(),
                |word| format!("{word}{}", raw.strip_prefix(bare).unwrap_or_default()),
            )
        };
        if restored.contains('ё') {
            if preset {
                restored
            } else {
                restored.replace('ё', "+ё")
            }
        } else if let Some((accent, e)) = self.models.exceptions.exception(clean) {
            let letters = restored.chars().filter(|&letter| letter != '+');
            let chosen_yo = e.filter(|&index| !preset || restored.chars().nth(index) == Some('+'));
            if preset {
                shift_yo(
                    &restored,
                    chosen_yo
                        .filter(|_| restored.matches('+').count() == 1)
                        .map(|index| index + 1),
                )
            } else {
                insert_stress(letters, Some(accent), chosen_yo)
            }
        } else {
            let vowels = restored
                .chars()
                .enumerate()
                .filter_map(|(index, letter)| VOWELS.contains(letter).then_some(index))
                .collect::<Vec<_>>();
            let stressed = if preset {
                None
            } else if let [only] = vowels.as_slice() {
                Some(*only)
            } else {
                best(stress).and_then(|index| vowels.get(index).copied())
            };
            let candidate = best(yo)
                .and_then(|index| index.checked_sub(1))
                .and_then(|index| {
                    restored
                        .chars()
                        .enumerate()
                        .filter_map(|(position, letter)| (letter == 'е').then_some(position))
                        .nth(index)
                });
            let restore_yo = candidate.filter(|&index| {
                !listed
                    && if preset {
                        !["сует", "съем", "мел", "стек"].contains(&clean)
                            && index
                                .checked_sub(1)
                                .is_some_and(|prior| restored.chars().nth(prior) == Some('+'))
                    } else {
                        best(stress)
                            .is_some_and(|prediction| vowels.get(prediction) == Some(&index))
                    }
            });
            insert_stress(restored.chars(), stressed, restore_yo)
        }
    }

    fn dictionary(&self, sentence: &str, original: &str) -> String {
        let preset = self
            .word
            .find_iter(original)
            .filter_map(|word| word.as_str().contains('+').then_some(word.as_str()))
            .collect::<Vec<_>>();
        let source = self
            .word
            .find_iter(original)
            .map(|word| word.as_str().replace('+', ""))
            .collect::<Vec<_>>();
        let mut offset = 0;
        self.compound
            .replace_all(sentence, |captures: &regex::Captures<'_>| {
                let raw = &captures[0];
                let parts = raw
                    .split('-')
                    .map(|part| {
                        let bare = part.replace('+', "");
                        let key = source
                            .get(offset)
                            .filter(|source_word| {
                                source_word.replace('ё', "е") == bare.replace('ё', "е")
                            })
                            .map_or(bare, Clone::clone);
                        offset += 1;
                        (part, key)
                    })
                    .collect::<Vec<_>>();
                let key = parts
                    .iter()
                    .map(|(_, part_key)| part_key.as_str())
                    .collect::<Vec<_>>()
                    .join("-");
                if parts.len() > 1
                    && parts.iter().all(|(part, _)| !preset.contains(part))
                    && let Some(reading) = self.dict.string(&key)
                {
                    reading.to_owned()
                } else {
                    parts
                        .iter()
                        .map(|(part, bare)| {
                            if preset.contains(part) {
                                *part
                            } else {
                                self.dict.string(bare).unwrap_or(part)
                            }
                        })
                        .collect::<Vec<_>>()
                        .join("-")
                }
            })
            .into_owned()
    }

    pub fn finish(&self, accented: &str, voice_base: &str) -> Result<(String, bool)> {
        let trimmed = accented.trim_end();
        let oxytone = self
            .oxytone
            .is_match(trimmed.strip_suffix('.').unwrap_or(trimmed));
        let end_dot = !oxytone && trimmed.ends_with(char::is_alphabetic);
        let ended = if end_dot {
            format!("{trimmed}.")
        } else if oxytone && trimmed.ends_with('.') && !trimmed.ends_with("..") {
            trimmed.strip_suffix('.').unwrap_or(trimmed).to_owned()
        } else {
            accented.to_owned()
        };
        let stretched = self.stretch.iter().try_fold(ended, |spoken, re| {
            rewrite(re, &spoken, |groups| {
                format!("{}{}{}", &groups[1], &groups[2], &groups[2])
            })
        })?;
        let no_dash = stretched.trim_start_matches(['–', '—']).trim_start();
        let onset = match voice_base {
            "aidar" if self.ya.is_match(no_dash)? => format!("– {no_dash}"),
            "eugene" | "kseniya" if self.onset.is_match(no_dash) => format!("– {no_dash}"),
            "eugene" | "kseniya" | "aidar" => no_dash.to_owned(),
            _ => stretched,
        };
        Ok((onset, end_dot))
    }

    pub fn for_model(&self, spoken: &str) -> Result<String> {
        rewrite(&self.prefix, spoken, |captures| {
            format!("{} ", &captures[1])
        })
    }
}

fn best(scores: &[f32]) -> Option<usize> {
    scores
        .iter()
        .enumerate()
        .fold(None, |best, (index, &probability)| {
            if probability > best.map_or(0.5, |(_, best_score)| best_score) {
                Some((index, probability))
            } else {
                best
            }
        })
        .map(|(index, _)| index)
}

fn shift_yo(word: &str, yo: Option<usize>) -> String {
    insert_stress(word.chars(), None, yo)
}

fn insert_stress(
    letters: impl Iterator<Item = char>,
    stress: Option<usize>,
    yo: Option<usize>,
) -> String {
    letters
        .enumerate()
        .flat_map(|(index, letter)| {
            [
                ('+', stress == Some(index)),
                (if yo == Some(index) { 'ё' } else { letter }, true),
            ]
        })
        .filter_map(|(letter, keep)| keep.then_some(letter))
        .collect()
}
