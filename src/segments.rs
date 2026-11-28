use std::fmt::Write as _;

use fancy_regex::Regex;
use regex::Captures;

use crate::{
    assets::morph_tags,
    error::Result,
    normalize::{Normalizer, letter_name, symbol_name},
    punctuation::{punctuation, rewrite},
    replacements::Replacements,
};

pub struct Segment {
    pub text: String,
    pub pause: u32,
}

struct TextBlock {
    text: String,
    pause: u32,
    paragraph_break: bool,
}

pub fn segments(
    input: &str,
    normalize: &Normalizer<'_>,
    replacements: &Replacements<'_>,
) -> Result<Vec<Segment>> {
    let spaces = Regex::new(r"(?<![0-9])[\u{a0}\u{202f}\u{2000}-\u{200a}](?![0-9])")?;
    let spaced = rewrite(&spaces, input, |_| " ".to_owned())?;
    let lone = regex::Regex::new(
        r"(?i)^\s*((?:(?:прописная|заглавная)(?:\s+буква)?\s+)?)(\p{L})(\s*,?\s+(?:заглавная|прописная)(?:\s+буква)?)?\s*[.)]?\s*$",
    )?;
    let original = spaced.trim();
    let named = lone
        .captures(original)
        .and_then(|matchup| {
            let letter = matchup.get(2)?.as_str().chars().next()?;
            let start = matchup.get(1)?.as_str().to_lowercase();
            let end = matchup
                .get(3)
                .map_or("", |group| {
                    group.as_str().trim_matches([',', ' ', '\t', '\n'])
                })
                .to_lowercase();
            let name = letter_name(letter)?;
            let mut stressed = name.to_owned();
            if let Some(vowel) = name.find(|c| "аеёиоуыэюя".contains(c)) {
                stressed.insert(vowel, '+')
            }
            Some(if start.starts_with("заглавная") {
                format!("{stressed}, {}", start.trim())
            } else if !end.is_empty() {
                format!("{start}{stressed}, {end}")
            } else if start.is_empty() && !name.contains(' ') {
                match letter.to_uppercase().next() {
                    Some('В') => "в+э.".to_owned(),
                    Some('Ы') => "— +ы".to_owned(),
                    _ => {
                        let tail = name
                            .chars()
                            .next_back()
                            .filter(|c| "аеёиоуыэюя".contains(*c))
                            .map_or_else(String::new, |c| c.to_string());
                        format!("{stressed}{tail}.")
                    }
                }
            } else {
                format!("{start}{stressed}")
            })
        })
        .or_else(|| {
            symbol_name(original)
                .or_else(|| normalize.symbols.get(original).copied())
                .filter(|_| original.chars().count() == 1)
                .map(str::to_owned)
        });
    let input_text = named.as_deref().unwrap_or(&spaced);
    let paragraphs = if input_text.trim_start().starts_with("<speak")
        || input_text.trim_start().starts_with("<?xml")
    {
        ssml(input_text)?
    } else {
        paragraphs(input_text, normalize.morph)?
    };
    let pauses = regex::Regex::new(r"\{pause:(\d+)\}")?;
    let prospective = regex::Regex::new(r"\{prosody(?::\d+:\d+)?\}")?;
    let mut output = Vec::new();
    let mut prosody = None;
    paragraphs.into_iter().try_for_each(|paragraph| {
        let replaced = replacements.apply(&paragraph.text)?;
        let (mut pieces, from) =
            pauses
                .captures_iter(&replaced)
                .fold((Vec::new(), 0), |(mut pieces, from), hit| {
                    let next = hit.get(0).and_then(|found| {
                        let before = replaced.get(..found.start())?.trim_end();
                        let after = replaced.get(found.end()..)?.trim_start();
                        let boundary = before.is_empty()
                            || before.ends_with(['.', '!', '?', '…'])
                            || before.ends_with('}')
                                && pauses
                                    .find_iter(before)
                                    .last()
                                    .is_some_and(|last| last.end() == before.len())
                            || after.is_empty()
                            || pauses.find(after).is_some_and(|first| first.start() == 0);
                        boundary
                            .then_some((found, hit[1].parse::<u32>().unwrap_or(10_000).min(10_000)))
                    });
                    if let Some((found, duration)) = next {
                        pieces.push((
                            replaced.get(from..found.start()).unwrap_or_default(),
                            Some(duration),
                        ));
                        (pieces, found.end())
                    } else {
                        (pieces, from)
                    }
                });
        pieces.push((replaced.get(from..).unwrap_or_default(), None));
        let mut open_reply = false;
        pieces
            .iter()
            .enumerate()
            .try_for_each(|(index, &(piece, pause))| -> Result<()> {
                let sentences = sentences(piece)?;
                let marker_end = index + 2 == pieces.len()
                    && pieces
                        .last()
                        .is_some_and(|(tail, _)| tail.trim().is_empty());
                let paragraph_break = if paragraph.paragraph_break { 300 } else { 0 };
                if sentences.is_empty() {
                    if let Some(millis) = pause {
                        add_pause(&mut output, millis);
                    } else if paragraph.pause > 0 {
                        output.push(Segment {
                            text: String::new(),
                            pause: paragraph.pause,
                        });
                    }
                }
                sentences
                    .iter()
                    .enumerate()
                    .try_for_each(|(part, sentence)| -> Result<()> {
                        let last = part + 1 == sentences.len();
                        let duration = if last {
                            pause.map_or(paragraph.pause + paragraph_break, |millis| {
                                millis + if marker_end { paragraph_break } else { 0 }
                            })
                        } else {
                            0
                        };
                        let initial = prospective
                            .find(sentence)
                            .filter(|found| found.start() == 0);
                        let at = initial.map_or(0, |found| found.end());
                        let body = sentence.get(at..).unwrap_or_default();
                        let author_lead = |candidate: &str| {
                            candidate.strip_prefix(['–', '—', '-']).is_some_and(|tail| {
                                tail.starts_with(char::is_whitespace)
                                    && tail.trim_start().starts_with(char::is_lowercase)
                            })
                        };
                        let dialogue = body.starts_with(['«', '"', '“', '„'])
                            || body
                                .strip_prefix(['–', '—', '-'])
                                .is_some_and(|tail| tail.starts_with(char::is_whitespace));
                        let insertion = Regex::new(r#"(?<=[,.!?…»"“”])\s[—–-]\s(?=\p{Ll})"#)?;
                        let dash = Regex::new(r#"(?<=[,.!?…»"“”])\s[—–-]\s"#)?;
                        let part_text = if !author_lead(body)
                            && (dialogue
                                || open_reply
                                || insertion.is_match(body)?
                                || sentences
                                    .get(part + 1)
                                    .is_some_and(|next| author_lead(next)))
                        {
                            let (mut parts, offset) = dash.find_iter(body).try_fold(
                                (Vec::new(), 0),
                                |(mut parts, offset), matched| {
                                    let found = matched?;
                                    parts.push(body.get(offset..found.start()).unwrap_or_default());
                                    Ok::<_, fancy_regex::Error>((parts, found.end()))
                                },
                            )?;
                            parts.push(body.get(offset..).unwrap_or_default());
                            open_reply =
                                parts.len() % 2 == 1 && !body.trim_end().ends_with(['»', '"', '”']);
                            parts
                        } else {
                            open_reply = false;
                            vec![body]
                        };
                        let count = part_text.len();
                        part_text
                            .into_iter()
                            .enumerate()
                            .for_each(|(subpart, text)| {
                                let prefix = if subpart == 0 {
                                    initial
                                        .map(|found| found.as_str())
                                        .or(prosody.as_deref())
                                        .unwrap_or_default()
                                } else {
                                    prosody.as_deref().unwrap_or_default()
                                };
                                let spoken = format!("{prefix}{text}");
                                prospective.find_iter(&spoken).last().into_iter().for_each(
                                    |marker| {
                                        prosody = (marker.as_str() != "{prosody}")
                                            .then(|| marker.as_str().to_owned());
                                    },
                                );
                                output.push(Segment {
                                    text: spoken,
                                    pause: if subpart + 1 == count { duration } else { 0 },
                                });
                            });
                        Ok(())
                    })
            })
    })?;
    Ok(output)
}

fn add_pause(output: &mut Vec<Segment>, millis: u32) {
    if let Some(previous) = output.last_mut() {
        previous.pause = previous.pause.saturating_add(millis);
    } else {
        output.push(Segment {
            text: String::new(),
            pause: millis,
        });
    }
}

fn paragraphs(text: &str, morph: &[u8]) -> Result<Vec<TextBlock>> {
    let hyphen = regex::Regex::new(r"([А-Яа-яЁё]+)-\n[ \t]*([А-Яа-яЁё]+)")?;
    let unified = text.replace("\r\n", "\n");
    let glued = hyphen.replace_all(&unified, |matchup: &Captures<'_>| {
        let before = &matchup[1];
        let after = &matchup[2];
        let fused = format!("{before}{after}");
        if after.starts_with(char::is_uppercase)
            || [
                "по", "кое", "кой", "из", "во", "в", "за", "на", "под", "над", "от", "до", "обо",
                "о",
            ]
            .contains(&before.to_lowercase().as_str())
            || ["то", "либо", "нибудь", "таки", "ка", "де"].contains(&after)
            || morph_tags(morph, after) != 0 && morph_tags(morph, &fused) == 0
        {
            format!("{before}-{after}")
        } else {
            fused
        }
    });
    let soft = rewrite(
        &Regex::new(r"(?<!\n)\n(?=[ \t]*[а-яё])")?,
        &glued,
        |_| " ".to_owned(),
    )?;
    let lines = soft.lines().map(str::trim).filter(|line| !line.is_empty());
    let count = lines.clone().count();
    Ok(lines
        .enumerate()
        .map(|(index, line)| TextBlock {
            text: line.to_owned(),
            pause: 0,
            paragraph_break: index + 1 < count,
        })
        .collect())
}

fn sentences(text: &str) -> Result<Vec<String>> {
    let punctuated = punctuation(text)?;
    let cuts = Regex::new(r"(?i)(?<=[.!?…])(?<!\s[а-яёa-z]\.)(?<!^[а-яёa-z]\.)\s+")?;
    let last_word = regex::Regex::new(r#"(?i)(?:^|[\s(\[«"])([а-яёa-z]+)\.$"#)?;
    let keep_together = |first: &str, after: &str| {
        last_word
            .captures(first)
            .and_then(|capture| capture.get(1))
            .is_some_and(|word| {
                let short = word.as_str().to_lowercase();
                [
                    "оз",
                    "гр",
                    "гг",
                    "вв",
                    "стр",
                    "св",
                    "см",
                    "др",
                    "пр",
                    "рис",
                    "табл",
                    "ср",
                    "им",
                    "ул",
                    "корп",
                    "кв",
                    "проф",
                    "акад",
                    "чл",
                    "мл",
                    "ст",
                    "изд",
                    "тыс",
                    "руб",
                    "коп",
                    "напр",
                    "англ",
                    "нем",
                    "фр",
                    "лат",
                    "греч",
                    "букв",
                    "прим",
                    "перев",
                    "мин",
                    "макс",
                    "обл",
                    "гл",
                ]
                .contains(&short.as_str())
                    || ["прил", "чел", "ум", "род", "ок"].contains(&short.as_str())
                        && after.starts_with(|c: char| c.is_lowercase() || c.is_ascii_digit())
            })
    };
    let cleaned = punctuated.trim();
    let (mut pieces, end) =
        cuts.find_iter(cleaned)
            .try_fold((Vec::new(), 0), |(mut pieces, start), found| {
                let split = found?;
                let next = cleaned.get(split.end()..).unwrap_or_default();
                let sentence = cleaned.get(start..split.start()).unwrap_or_default();
                if keep_together(sentence, next) {
                    Ok((pieces, start))
                } else {
                    pieces.push(sentence);
                    Ok::<_, fancy_regex::Error>((pieces, split.end()))
                }
            })?;
    pieces.extend(cleaned.get(end..));
    let url = regex::Regex::new(
        r"(?:https?://|www\.)\S+|[\w.+-]+@[\w-]+(?:\.[\w-]+)+|(?:[a-z0-9-]+\.)+[a-z]{2,}/\S+",
    )?;
    Ok(pieces
        .into_iter()
        .flat_map(|sentence| {
            let mut tail = sentence.trim();
            let url_pattern = &url;
            std::iter::from_fn(move || {
                if tail.is_empty() {
                    None
                } else if tail.encode_utf16().count() <= 144 {
                    Some(std::mem::take(&mut tail).to_owned())
                } else {
                    let (head, rest) = split_chunk(tail, url_pattern);
                    tail = rest;
                    Some(head.to_owned())
                }
            })
        })
        .collect())
}

fn split_chunk<'a>(text: &'a str, url: &regex::Regex) -> (&'a str, &'a str) {
    let letters = text.char_indices().collect::<Vec<_>>();
    let limit = letters
        .iter()
        .scan(0, |length, &(index, letter)| {
            *length += letter.len_utf16();
            Some((index, *length))
        })
        .take_while(|&(_, length)| length <= 145)
        .last()
        .map_or(0, |(index, _)| index);
    let urls = url.find_iter(text).collect::<Vec<_>>();
    let at = |index: usize| letters.get(index).map(|&(_, c)| c);
    let digit = |index| at(index).is_some_and(|c| c.is_ascii_digit());
    let number = |index| at(index).is_some_and(|c| c.is_ascii_digit() || "№§".contains(c));
    let find = |needle, predicate: &dyn Fn(usize) -> bool| {
        letters
            .iter()
            .enumerate()
            .rev()
            .find_map(|(position, &(byte, letter))| {
                let acceptable = byte > 0
                    && byte <= limit
                    && letter == needle
                    && !urls
                        .iter()
                        .any(|found| (found.start()..found.end()).contains(&byte))
                    && !(digit(position - 1)
                        && (letter == ',' && digit(position + 1)
                            || letter == ' '
                                && digit(position + 1)
                                && digit(position + 2)
                                && digit(position + 3)
                                && !digit(position + 4)));
                (acceptable && predicate(position)).then_some(byte)
            })
    };
    let first_choice = |i| {
        let short_left = letters.get(..i).map_or(0, |part| {
            part.iter()
                .rev()
                .take_while(|(_, c)| c.is_alphabetic())
                .count()
        });
        let right = letters.get(i + 1..).map_or(0, |part| {
            part.iter().take_while(|(_, c)| c.is_alphabetic()).count()
        });
        let abbreviation = (1..=3).contains(&short_left)
            && (1..=5).contains(&right)
            && at(i + right + 1) == Some('.')
            && i + right + 2 < letters.len();
        !number(i - 1) && !number(i + 1) && at(i - 1) != Some('.') && !abbreviation
    };
    let second_choice = |i| !digit(i - 1);
    let third_choice = |i| !digit(i - 1) || !at(i + 1).is_some_and(char::is_alphabetic);
    let space_rules: [&dyn Fn(usize) -> bool; 3] = [&first_choice, &second_choice, &third_choice];
    let cut = find(',', &|_| true)
        .or_else(|| {
            space_rules
                .into_iter()
                .find_map(|rule| find(' ', &|i| i >= 20 && rule(i)))
        })
        .or_else(|| space_rules.into_iter().find_map(|rule| find(' ', rule)))
        .or_else(|| find(' ', &|_| true));
    let end = cut
        .and_then(|position| {
            text.get(position..)
                .and_then(|tail| tail.chars().next())
                .map(|letter| position + letter.len_utf8())
        })
        .or_else(|| {
            urls.iter()
                .find(|found| found.start() <= limit && found.end() > limit)
                .map(regex::Match::end)
        })
        .unwrap_or_else(|| {
            text.get(limit..)
                .and_then(|tail| tail.chars().next())
                .map_or(text.len(), |letter| limit + letter.len_utf8())
        });
    let head = text
        .get(..end)
        .unwrap_or_default()
        .trim()
        .trim_end_matches(',');
    (head, text.get(end..).unwrap_or_default().trim())
}

fn ssml(text: &str) -> Result<Vec<TextBlock>> {
    let tags = regex::Regex::new(r"<\?[^>]*\?>|<(/?)([a-zA-Z]+)([^>]*?)(/?)>")?;
    let attrs = regex::Regex::new(r#"([a-zA-Z]+)\s*=\s*"([^"]*)""#)?;
    let entities = regex::Regex::new(r"&(#x[0-9a-fA-F]+|#[0-9]+|amp|lt|gt|quot|apos);")?;
    let decode = |chunk: &str| {
        entities
            .replace_all(chunk, |capture: &Captures<'_>| {
                let code = &capture[1];
                let decoded = match code {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    _ => code
                        .strip_prefix("#x")
                        .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                        .or_else(|| code.strip_prefix('#').and_then(|val| val.parse().ok()))
                        .and_then(char::from_u32),
                };
                decoded.map_or_else(|| capture[0].to_owned(), |letter| letter.to_string())
            })
            .into_owned()
    };
    let mut paragraphs = Vec::new();
    let mut buffer = String::new();
    let mut styles = Vec::new();
    let mut style = (100_u32, 100_u32);
    let mut pending = false;
    let mut position = 0;
    let append = |output: &mut String, chunk: &str, transition: &mut bool, (rate, pitch)| {
        let decoded = decode(chunk);
        if *transition && !decoded.trim().is_empty() {
            let rest = decoded.trim_start();
            output.push_str(
                decoded
                    .get(..decoded.len() - rest.len())
                    .unwrap_or_default(),
            );
            if (rate, pitch) == (100, 100) {
                output.push_str("{prosody}")
            } else {
                let _written = write!(output, "{{prosody:{rate}:{pitch}}}");
            }
            output.push_str(rest);
            *transition = false;
        } else {
            output.push_str(&decoded);
        }
    };
    let flush = |blocks: &mut Vec<TextBlock>, output: &mut String, pause, paragraph_break| {
        if !output.is_empty() {
            blocks.push(TextBlock {
                text: std::mem::take(output),
                pause,
                paragraph_break,
            });
        } else if let Some(last) = blocks.last_mut() {
            last.pause = last.pause.saturating_add(pause);
            last.paragraph_break |= paragraph_break;
        } else if pause > 0 {
            blocks.push(TextBlock {
                text: String::new(),
                pause,
                paragraph_break,
            });
        }
    };
    tags.captures_iter(text).for_each(|tag| {
        if let Some(found) = tag.get(0) {
            append(
                &mut buffer,
                text.get(position..found.start()).unwrap_or_default(),
                &mut pending,
                style,
            );
            position = found.end();
            let name = tag.get(2).map_or("", |part| part.as_str());
            let closing = tag.get(1).is_some_and(|part| part.as_str() == "/");
            let keys = attrs
                .captures_iter(tag.get(3).map_or("", |part| part.as_str()))
                .filter_map(|attr| Some((attr.get(1)?.as_str(), attr.get(2)?.as_str())))
                .collect::<std::collections::HashMap<_, _>>();
            match (name, closing) {
                ("break", false) => {
                    let duration = keys
                        .get("time")
                        .and_then(|time| {
                            if let Some(ms) = time.strip_suffix("ms") {
                                ms.trim().parse::<u32>().ok()
                            } else if let Some(seconds) = time.strip_suffix('s') {
                                scaled(seconds.trim(), 1000)
                            } else {
                                time.parse().ok()
                            }
                        })
                        .unwrap_or_else(|| match keys.get("strength").copied() {
                            Some("x-weak") => 25,
                            Some("weak") => 75,
                            Some("strong") => 300,
                            Some("x-strong") => 1000,
                            _ => 150,
                        });
                    flush(&mut paragraphs, &mut buffer, duration.min(10_000), false);
                }
                ("prosody", true) => {
                    if let Some(saved) = styles.pop() {
                        style = saved;
                        pending = true
                    }
                }
                ("prosody", false) => {
                    styles.push(style);
                    style = (
                        keys.get("rate").map_or(style.0, |v| percent(v, false)),
                        keys.get("pitch").map_or(style.1, |v| percent(v, true)),
                    );
                    pending = true;
                }
                ("emphasis", _) => buffer.push('*'),
                ("s" | "p", true) => flush(&mut paragraphs, &mut buffer, 0, name == "p"),
                _ => {}
            }
        }
    });
    append(
        &mut buffer,
        text.get(position..).unwrap_or_default(),
        &mut pending,
        style,
    );
    flush(&mut paragraphs, &mut buffer, 0, false);
    paragraphs.retain(|paragraph| !paragraph.text.trim().is_empty() || paragraph.pause > 0);
    Ok(paragraphs)
}

fn scaled(number: &str, multiplier: u32) -> Option<u32> {
    let (whole, fractional) = number.split_once('.').unwrap_or((number, ""));
    let integer = if whole.is_empty() {
        0
    } else {
        whole.parse::<u32>().ok()?
    };
    let fraction =
        fractional
            .bytes()
            .take(3)
            .try_fold((0_u32, 1_u32), |(part, scale), digit| {
                digit
                    .is_ascii_digit()
                    .then(|| (part * 10 + u32::from(digit - b'0'), scale * 10))
            })?;
    Some(
        integer
            .saturating_mul(multiplier)
            .saturating_add((fraction.0 * multiplier + fraction.1 / 2) / fraction.1),
    )
}

fn percent(value: &str, pitch: bool) -> u32 {
    match value {
        "x-low" if pitch => 75,
        "low" if pitch => 85,
        "high" if pitch => 115,
        "x-high" if pitch => 125,
        "robot" if pitch => 0,
        "x-slow" if !pitch => 50,
        "slow" if !pitch => 80,
        "fast" if !pitch => 120,
        "x-fast" if !pitch => 150,
        _ => value.strip_suffix('%').map_or_else(
            || scaled(value, 100).unwrap_or(100),
            |rate| {
                if pitch && let Some(change) = rate.strip_prefix('+') {
                    100_u32.saturating_add(scaled(change, 1).unwrap_or_default())
                } else if pitch && let Some(change) = rate.strip_prefix('-') {
                    100_u32.saturating_sub(scaled(change, 1).unwrap_or_default())
                } else {
                    scaled(rate, 1).unwrap_or(100)
                }
            },
        ),
    }
}
