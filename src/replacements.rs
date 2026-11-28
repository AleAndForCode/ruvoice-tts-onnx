use std::collections::{HashMap, HashSet};

use fancy_regex::Regex;
use regex::escape;

use crate::{
    error::{Error, Result},
    punctuation::rewrite,
};

pub fn dictionary_line(line: &str) -> Option<(&str, &str)> {
    let text = line.trim();
    if text.starts_with('#') && !text.starts_with("##") {
        None
    } else {
        let separator = if text.starts_with('~') && text.contains(" = ") {
            " = "
        } else {
            "="
        };
        let (key, reading) = text.split_once(separator)?;
        (!key.trim().is_empty()).then_some((key.trim(), reading.trim()))
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Literal,
    Sensitive,
    Pattern,
}

struct Rule<'a> {
    key: &'a str,
    value: &'a str,
    kind: Kind,
    tokens: Vec<&'a str>,
}

pub struct Replacements<'a> {
    rules: Vec<Rule<'a>>,
    anchor: HashMap<&'a str, Vec<usize>>,
    always: Vec<usize>,
    words: regex::Regex,
    spaces: regex::Regex,
}

const SPACE_CLASS: &str = r"[ \u{00a0}\u{202f}\u{2000}-\u{200a}]";

impl<'a> Replacements<'a> {
    pub fn new(dictionary: &'a str) -> Result<Self> {
        let words = regex::Regex::new(r"[\p{L}0-9]+")?;
        let entries = dictionary
            .lines()
            .filter_map(dictionary_line)
            .chain([("малек", "малёк")])
            .enumerate()
            .fold(HashMap::new(), |mut keys, (order, (key, value))| {
                let _earlier = keys.insert(key, (order, value));
                keys
            });
        let mut ordered = entries.into_iter().collect::<Vec<_>>();
        ordered.sort_unstable_by_key(|(key, (order, _))| {
            (std::cmp::Reverse(key.encode_utf16().count()), *order)
        });
        let rules = ordered
            .into_iter()
            .map(|(raw, (_, value))| {
                let (key, kind) = if let Some(pattern) = raw.strip_prefix('~') {
                    (pattern, Kind::Pattern)
                } else if raw.starts_with("$$") || raw.starts_with("##") {
                    (raw.get(1..).unwrap_or(raw), Kind::Literal)
                } else if let Some(sensitive) = raw.strip_prefix('$') {
                    (sensitive, Kind::Sensitive)
                } else {
                    (raw, Kind::Literal)
                };
                let is_mask = masked(key);
                let tokens = if matches!(kind, Kind::Pattern) {
                    Vec::new()
                } else {
                    words
                        .find_iter(key)
                        .filter_map(|found| {
                            let head = key.get(..found.start())?;
                            let tail = key.get(found.end()..)?;
                            (!(is_mask && (head.ends_with('*') || tail.starts_with('*'))))
                                .then_some(found.as_str())
                        })
                        .collect()
                };
                Rule {
                    key,
                    value: if value == "{skip}" { "" } else { value },
                    kind,
                    tokens,
                }
            })
            .collect::<Vec<_>>();
        let counts = rules
            .iter()
            .flat_map(|rule| rule.tokens.iter().copied())
            .fold(HashMap::new(), |mut counts, token| {
                *counts.entry(token).or_insert(0_usize) += 1;
                counts
            });
        let (anchor, always) = rules.iter().enumerate().fold(
            (HashMap::<&str, Vec<usize>>::new(), Vec::new()),
            |(mut anchor, mut always), (index, rule)| {
                if let Some(key) = rule.tokens.iter().min_by_key(|&&token| {
                    (counts.get(token).copied(), std::cmp::Reverse(token.len()))
                }) {
                    anchor.entry(key).or_default().push(index);
                } else {
                    always.push(index);
                }
                (anchor, always)
            },
        );
        Ok(Self {
            rules,
            anchor,
            always,
            words,
            spaces: regex::Regex::new(" {2,}")?,
        })
    }

    pub fn apply(&self, text: &str) -> Result<String> {
        let lower = text.to_lowercase();
        let words = self
            .words
            .find_iter(&lower)
            .map(|found| found.as_str())
            .collect::<HashSet<_>>();
        let mut active = self
            .always
            .iter()
            .copied()
            .chain(
                words
                    .iter()
                    .flat_map(|word| self.anchor.get(word).into_iter().flatten().copied()),
            )
            .collect::<Vec<_>>();
        active.sort_unstable();
        active.dedup();
        let result = active
            .into_iter()
            .filter_map(|index| self.rules.get(index))
            .filter(|rule| {
                rule.tokens
                    .iter()
                    .all(|word| words.contains(word.to_lowercase().as_str()))
            })
            .try_fold(text.to_owned(), |source, rule| rule.apply(&source))?;
        Ok(self.spaces.replace_all(result.trim(), " ").into_owned())
    }
}

fn masked(key: &str) -> bool {
    key.contains('*') && key.chars().any(word_character)
}

fn word_character(letter: char) -> bool {
    letter.is_alphabetic() || letter.is_ascii_digit()
}

fn spell_case(reading: String, raw: &str) -> String {
    let bare = reading.replace('+', "");
    if bare.to_lowercase().replace('ё', "е") == raw.to_lowercase().replace('ё', "е") {
        let mut letters = raw.chars();
        reading
            .chars()
            .flat_map(|letter| {
                if letter == '+' || letters.next().is_some_and(char::is_lowercase) {
                    letter.to_lowercase().collect::<Vec<_>>()
                } else {
                    letter.to_uppercase().collect::<Vec<_>>()
                }
            })
            .collect()
    } else {
        reading
    }
}

impl Rule<'_> {
    fn apply(&self, source: &str) -> Result<String> {
        match self.kind {
            Kind::Pattern => self.apply_pattern(source),
            Kind::Literal | Kind::Sensitive => self.apply_key(source),
        }
    }

    fn apply_pattern(&self, source: &str) -> Result<String> {
        let pattern = self
            .key
            .replace(r"\Q", "")
            .replace(r"\E", "")
            .replace(
                r"(?<=(?<![\p{L}+])(?:в|во|о|об|к|ко|по|при|на)\s)",
                r"(?<=(?:^|[^\p{L}+])(?:в|во|о|об|к|ко|по|при|на)\s)",
            )
            .replace(
                r"(?<!(?<![\p{L}+])вы(?![\p{L}+])[^.!?;]{0,60})",
                r"(?<!(?:^|[^\p{L}+])вы[^\p{L}+.!?;][^.!?;]{0,59})",
            );
        let regex = Regex::new(&format!("(?i){pattern}")).map_err(|error| Error::RuleRegex {
            pattern: pattern.clone(),
            source: error,
        })?;
        rewrite(&regex, source, |captures| {
            let mut replacement = String::new();
            captures.expand(self.value, &mut replacement);
            replacement
        })
    }

    fn apply_key(&self, source: &str) -> Result<String> {
        let key = self.key;
        let mask = masked(key);
        let edge = |letter| word_character(letter) || mask && letter == '*';
        let boundary =
            key.chars().next().is_some_and(edge) && key.chars().next_back().is_some_and(edge);
        let escape_part = |part: &str| {
            part.split(',')
                .map(|piece| {
                    piece
                        .split(' ')
                        .map(escape)
                        .collect::<Vec<_>>()
                        .join(SPACE_CLASS)
                })
                .collect::<Vec<_>>()
                .join(r",\s*")
        };
        let body = if mask {
            key.split('*')
                .map(escape_part)
                .collect::<Vec<_>>()
                .join(r"([\p{L}0-9-]*)")
        } else {
            escape_part(key)
        };
        let flags = if matches!(self.kind, Kind::Sensitive) {
            ""
        } else {
            "(?i)"
        };
        let pattern = if boundary {
            format!(r"{flags}(?<![\p{{L}}0-9]){body}(?![\p{{L}}0-9])")
        } else {
            format!("{flags}{body}")
        };
        let regex = Regex::new(&pattern).map_err(|error| Error::RuleRegex {
            pattern: pattern.clone(),
            source: error,
        })?;
        let value = if mask {
            implicit_stars(key, self.value)
        } else {
            self.value.to_owned()
        };
        rewrite(&regex, source, |captures| {
            let reading = if mask {
                let mut group = 0;
                value.chars().fold(String::new(), |mut out, character| {
                    if character == '*' {
                        group += 1;
                        if let Some(found) = captures.get(group) {
                            out.push_str(found.as_str())
                        }
                    } else {
                        out.push(character);
                    }
                    out
                })
            } else {
                value.clone()
            };
            spell_case(reading, &captures[0])
        })
    }
}

fn implicit_stars(key: &str, value: &str) -> String {
    if value.is_empty() || value.contains('*') {
        value.to_owned()
    } else {
        let parts = key.split_whitespace().collect::<Vec<_>>();
        let words = value.split_whitespace().collect::<Vec<_>>();
        if parts.len() == words.len()
            && parts
                .iter()
                .all(|part| !part.trim_matches('*').contains('*'))
        {
            parts
                .iter()
                .zip(words)
                .map(|(part, word)| {
                    format!(
                        "{}{word}{}",
                        if part.starts_with('*') { "*" } else { "" },
                        if part.len() > 1 && part.ends_with('*') {
                            "*"
                        } else {
                            ""
                        }
                    )
                })
                .collect::<Vec<_>>()
                .join(" ")
        } else {
            let leading = usize::from(key.starts_with('*'));
            let trailing = if key.ends_with('*') && key.len() > 1 {
                key.matches('*').count() - leading
            } else {
                0
            };
            format!("{}{value}{}", "*".repeat(leading), "*".repeat(trailing))
        }
    }
}
