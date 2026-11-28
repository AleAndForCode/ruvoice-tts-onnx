use std::collections::BTreeMap;

use fancy_regex::Regex;
use serde::Serialize;

use crate::{
    assets::{Header, morph_tags},
    error::Result,
    punctuation::rewrite,
};

const PUNCTUATION: &str = ",.;:!?…–—-";

pub fn frames(millis: u32) -> i64 {
    10 + (i64::from(millis) * 2 + 12) / 25
}

#[derive(Clone, Copy)]
enum Sentence {
    Statement,
    Exclamation,
    General,
    Wh,
    Alternative,
    Tag,
}

impl Sentence {
    const fn label(self) -> &'static str {
        match self {
            Self::Statement => "st",
            Self::Exclamation => "exclam",
            Self::General => "general_q",
            Self::Wh => "wh_q",
            Self::Alternative => "alternative_q",
            Self::Tag => "tag_q",
        }
    }
}

#[derive(Clone, Copy)]
struct Mark {
    rate: f32,
    pitch: f32,
    focus: i64,
    pause: u32,
}

impl Default for Mark {
    fn default() -> Self {
        Self {
            rate: 1.0,
            pitch: 1.0,
            focus: 0,
            pause: 0,
        }
    }
}

pub struct Marked {
    pub text: String,
    words: Vec<(String, Mark)>,
    sentence: Sentence,
}

#[derive(Serialize)]
pub struct Speech {
    pub pause: u32,
    pub seq: Vec<i64>,
    rates: Vec<f32>,
    pitches: Vec<f32>,
    type_ids: Vec<i64>,
    focus: Vec<i64>,
    overrides: Vec<i64>,
}

pub struct Prosody<'a> {
    header: &'a Header,
    tags: regex::Regex,
    mark: regex::Regex,
    word: regex::Regex,
    focus: regex::Regex,
    tokens: regex::Regex,
    exclamation: regex::Regex,
    vocative: regex::Regex,
    last_word: Regex,
    verbs: regex::Regex,
}

impl<'a> Prosody<'a> {
    pub fn new(header: &'a Header) -> Result<Self> {
        Ok(Self {
            header,
            tags: regex::Regex::new(&format!(
                "(?i){}",
                header
                    .tag_patterns
                    .iter()
                    .map(|pattern| format!("(?:{pattern})"))
                    .collect::<Vec<_>>()
                    .join("|")
            ))?,
            mark: regex::Regex::new(r"\{prosody(?::([0-9]+):([0-9]+))?\}|\{pause:([0-9]+)\}")?,
            word: regex::Regex::new(r"\p{L}[\p{L}+-]*")?,
            focus: regex::Regex::new(r"\*([^*\s](?:[^*]*?[^*\s])?)\*")?,
            tokens: regex::Regex::new(r"\S+")?,
            exclamation: regex::Regex::new(
                r"^[^\p{L}]*\p{L}[\p{L}+-]*(?:[^\p{L}?]*\s\p{L}[\p{L}+-]*)?[^\p{L}?*]*!\W*$",
            )?,
            vocative: regex::Regex::new(r"\p{L}[\p{L}+-]*\W+\p{Lu}[\p{L}+-]*\W*$")?,
            last_word: Regex::new(r"\p{L}[\p{L}+-]*(?=[^\p{L}]*$)")?,
            verbs: regex::Regex::new(
                r"^[а-яё]+(?:[её]т|ит|ут|ют|ат|ят|[её]шь|ишь|[её]м|им|[её]те|ите|л|ла|ло|ли|ть|ти|чь|ай|яй|уй|юй|ой|ей|йте|ся|сь)$",
            )?,
        })
    }

    fn classify(&self, text: &str) -> Sentence {
        let bare = text.trim_matches(|c: char| c.is_whitespace() || "«»“„”’\"".contains(c));
        let tail = if ["?!", "?..", "?..."]
            .iter()
            .any(|suffix| bare.ends_with(suffix))
        {
            bare.trim_end_matches(['.', '!'])
        } else {
            bare
        };
        if tail.ends_with('?') {
            let normalized = tail
                .to_lowercase()
                .replace('+', "")
                .replace('ё', "е")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if self.tags.is_match(&normalized) {
                Sentence::Tag
            } else if self
                .word
                .find_iter(&normalized)
                .take(8)
                .map(|word| word.as_str())
                .filter(|word| {
                    !self
                        .header
                        .leading_fillers
                        .iter()
                        .any(|entry| entry == word)
                })
                .take(4)
                .any(|word| self.header.wh_forms.iter().any(|entry| entry == word))
            {
                Sentence::Wh
            } else if self
                .word
                .find_iter(&normalized)
                .any(|word| word.as_str() == "или")
            {
                Sentence::Alternative
            } else {
                Sentence::General
            }
        } else if bare.ends_with('!') {
            Sentence::Exclamation
        } else {
            Sentence::Statement
        }
    }

    pub fn parse(&self, sentence: &str, morph: &[u8]) -> Result<Marked> {
        let sentence_type = self.classify(sentence);
        let emphasis = match sentence_type {
            Sentence::Exclamation => {
                self.exclamation.is_match(sentence) && !self.vocative.is_match(sentence)
            }
            Sentence::General => {
                !sentence.contains('*')
                    && !self
                        .word
                        .find_iter(sentence)
                        .enumerate()
                        .any(|(index, word)| {
                            let raw = word.as_str();
                            let lower = raw.to_lowercase();
                            (index == 0 || raw.starts_with(char::is_lowercase))
                                && self.verbs.is_match(&lower)
                                && morph_tags(morph, &lower) == 0
                                && ![
                                    "ли",
                                    "или",
                                    "бы",
                                    "же",
                                    "уж",
                                    "ль",
                                    "ей",
                                    "пусть",
                                    "ведь",
                                    "здесь",
                                    "хоть",
                                    "чуть",
                                    "всем",
                                    "ним",
                                    "своей",
                                    "моей",
                                    "самой",
                                ]
                                .contains(&lower.as_str())
                        })
            }
            Sentence::Statement | Sentence::Wh | Sentence::Alternative | Sentence::Tag => false,
        };
        let focused_text = if emphasis {
            rewrite(&self.last_word, sentence, |found| {
                format!("*{}*", &found[0])
            })?
        } else {
            sentence.to_owned()
        };
        let stars = self
            .focus
            .captures_iter(&focused_text)
            .filter_map(|capture| Some((capture.get(0)?, capture.get(1)?)))
            .collect::<Vec<_>>();
        let markers = self
            .mark
            .captures_iter(&focused_text)
            .filter_map(|capture| {
                Some((
                    capture.get(0)?,
                    capture.get(1),
                    capture.get(2),
                    capture.get(3),
                ))
            })
            .collect::<Vec<_>>();
        let mut index = 0;
        let mut text = String::new();
        let mut marks = Vec::<(usize, Mark)>::new();
        let mut style = Mark::default();
        std::iter::from_fn(|| {
            let rest = focused_text.get(index..)?;
            let letter = rest.chars().next()?;
            if let Some((found, rate, pitch, pause)) =
                markers.iter().find(|(found, ..)| found.start() == index)
            {
                index = found.end();
                if let Some(duration) = pause {
                    let trimmed = text.trim_end().len();
                    text.truncate(trimmed);
                    marks.truncate(marks.partition_point(|(position, _)| *position < trimmed));
                    if !text.is_empty() {
                        if !text.ends_with(|c| PUNCTUATION.contains(c)) {
                            marks.push((text.len(), style));
                            text.push(',');
                        }
                        if let Some((_, last)) = marks.last_mut() {
                            last.pause = last.pause.saturating_add(
                                duration
                                    .as_str()
                                    .parse::<u32>()
                                    .unwrap_or_default()
                                    .min(10_000),
                            );
                        }
                        if focused_text.get(index..).is_some_and(|tail| {
                            !tail.is_empty() && !tail.starts_with(char::is_whitespace)
                        }) {
                            marks.push((text.len(), style));
                            text.push(' ');
                        }
                    }
                } else {
                    style.rate = rate
                        .and_then(|part| part.as_str().parse::<f32>().ok())
                        .filter(|number| number.is_finite())
                        .map_or(1.0, |number| number / 100.0);
                    style.pitch = pitch
                        .and_then(|part| part.as_str().parse::<f32>().ok())
                        .filter(|number| number.is_finite())
                        .map_or(1.0, |number| number / 100.0);
                }
            } else {
                let star = stars
                    .iter()
                    .any(|(whole, inner)| index == whole.start() || index == inner.end());
                if !star {
                    let focus = if stars
                        .iter()
                        .any(|(_, inner)| (inner.start()..inner.end()).contains(&index))
                    {
                        3
                    } else {
                        0
                    };
                    marks.push((text.len(), Mark { focus, ..style }));
                    text.push(letter);
                }
                index += letter.len_utf8();
            }
            Some(())
        })
        .for_each(|()| {});
        let words = self
            .tokens
            .find_iter(&text)
            .map(|found| {
                let from = marks.partition_point(|(pos, _)| *pos < found.start());
                let through = marks.partition_point(|(pos, _)| *pos < found.end());
                let mut mark = marks
                    .get(from)
                    .map_or_else(Mark::default, |(_, mark)| *mark);
                mark.pause = marks
                    .get(from..through)
                    .unwrap_or_default()
                    .iter()
                    .fold(0_u32, |total, (_, word)| total.saturating_add(word.pause));
                (key(found.as_str()), mark)
            })
            .collect();
        Ok(Marked {
            sentence: self.classify(&text),
            text,
            words,
        })
    }

    pub fn speech(
        &self,
        marked: &Marked,
        spoken: &str,
        model: &str,
        pause: u32,
        end_dot: bool,
    ) -> Speech {
        let ids = &self.header.symbol_to_id;
        let default = self
            .header
            .type2id
            .get(marked.sentence.label())
            .copied()
            .unwrap_or_default();
        let seq = std::iter::once(self.header.sos)
            .chain(model.chars())
            .chain(std::iter::once(self.header.eos))
            .filter_map(|letter| ids.get(&letter).copied())
            .collect::<Vec<_>>();
        let len = seq.len();
        let indexed = spoken
            .char_indices()
            .filter(|(_, letter)| ids.contains_key(letter))
            .collect::<Vec<_>>();
        let before = |offset| indexed.partition_point(|(index, _)| *index < offset) + 1;
        let mut cursor = 0;
        let mut end = 1;
        let mut pending = 0_u32;
        let mut used = vec![false; marked.words.len()];
        let mut duration = BTreeMap::new();
        let mut aligned = vec![Mark::default(); len];
        self.tokens.find_iter(spoken).for_each(|word| {
            let lookup = key(word.as_str());
            let index = (!lookup.is_empty())
                .then(|| {
                    marked
                        .words
                        .iter()
                        .enumerate()
                        .skip(cursor)
                        .take(8)
                        .find(|(_, (text, _))| *text == lookup)
                        .map(|(i, _)| i)
                })
                .flatten();
            if let Some(word_index) = index {
                cursor = word_index + 1
            }
            let marked_index =
                index.unwrap_or_else(|| cursor.min(marked.words.len().saturating_sub(1)));
            if let Some((_, mark)) = marked.words.get(marked_index) {
                let next = before(word.end());
                if let Some(range) = aligned.get_mut(end..next.min(len)) {
                    range.fill(*mark)
                }
                end = next;
                if let Some(first) = used.get_mut(marked_index)
                    && !*first
                {
                    *first = true;
                    pending = pending.saturating_add(mark.pause);
                }
                if pending > 0
                    && word
                        .as_str()
                        .chars()
                        .next_back()
                        .is_some_and(|last| PUNCTUATION.contains(last) && ids.contains_key(&last))
                {
                    let _preceding = duration.insert(next.saturating_sub(1), frames(pending));
                    pending = 0;
                }
            }
        });
        let focus = if aligned.iter().any(|mark| mark.focus != 0) {
            aligned.iter().map(|mark| mark.focus).collect()
        } else {
            vec![-1; len]
        };
        let overrides = (0..len)
            .map(|index| {
                duration.get(&index).copied().unwrap_or_else(|| {
                    if end_dot && index + 2 == len {
                        1
                    } else if index < 2 {
                        -1
                    } else if let Some(&(offset, letter)) = indexed.get(index - 1) {
                        match letter {
                            ',' | ';' | ':' => frames(100),
                            '–' | '—'
                                if !spoken
                                    .get(..offset)
                                    .unwrap_or_default()
                                    .trim_end()
                                    .ends_with(|c| PUNCTUATION.contains(c)) =>
                            {
                                frames(150)
                            }
                            _ => -1,
                        }
                    } else {
                        -1
                    }
                })
            })
            .collect();
        Speech {
            pause,
            seq,
            rates: aligned.iter().map(|mark| mark.rate).collect(),
            pitches: aligned.iter().map(|mark| mark.pitch).collect(),
            type_ids: vec![default; len],
            focus,
            overrides,
        }
    }
}

fn key(token: &str) -> String {
    token
        .chars()
        .filter(|c| c.is_alphabetic() || c.is_ascii_digit())
        .flat_map(char::to_lowercase)
        .map(|c| if c == 'ё' { 'е' } else { c })
        .collect()
}
