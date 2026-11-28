use std::collections::HashMap;

use fancy_regex::Regex;
use regex::Captures;

use crate::{
    error::Result,
    latin_words::*,
    numbers,
    punctuation::{punctuation, rewrite},
};

pub struct Normalizer<'a> {
    pub morph: &'a [u8],
    allowed: &'a str,
    pub emoji: HashMap<&'a str, &'a str>,
    pub symbols: HashMap<&'a str, &'a str>,
    pub emoji_width: usize,
    latin: regex::Regex,
    cyr_caps: Regex,
    cyr_lower: Regex,
    lat_caps: Regex,
    word: regex::Regex,
    accents: regex::Regex,
    parentheses: regex::Regex,
    plus: Regex,
    comma_edge: Regex,
}

impl<'a> Normalizer<'a> {
    pub fn new(
        morph: &'a [u8],
        allowed: &'a str,
        emoji: &'a str,
        symbols: &'a str,
    ) -> Result<Self> {
        let emoji_names = names(emoji);
        let emoji_width = emoji_names.keys().map(|key| key.len()).max().unwrap_or(1);
        Ok(Self {
            morph,
            allowed,
            emoji: emoji_names,
            emoji_width,
            symbols: names(symbols),
            latin: regex::Regex::new(r"[a-z]+")?,
            cyr_caps: Regex::new(r"(?<![\p{L}0-9])(?<![0-9]-)[А-ЯЁ]{2,6}(?![\p{L}0-9]|-[0-9])")?,
            cyr_lower: Regex::new(
                r"(?<![\p{L}0-9+\u{301}-])[А-ЯЁа-яё][а-яё]{1,4}(?![\p{L}0-9+\u{301}-])",
            )?,
            lat_caps: Regex::new(r"(?<![\p{L}0-9])(?<![0-9]-)[A-Z]{2,5}(?![\p{L}0-9]|-[0-9])")?,
            word: regex::Regex::new(r"\p{L}+")?,
            accents: regex::Regex::new(r"([аеёиоуыэюяАЕЁИОУЫЭЮЯ])[\u{301}\u{300}]")?,
            parentheses: regex::Regex::new(r"\s*[()\[\]]\s*")?,
            plus: Regex::new(r"\+(?![аеёиоуыэюяАЕЁИОУЫЭЮЯ])")?,
            comma_edge: Regex::new(r"^[\s,]+|(?<=[:;.!?…])\s*,|\s*,(?=\s*(?:[.!?…;:]|$))")?,
        })
    }

    pub fn prepare(&self, text: &str) -> Result<String> {
        let status_mark = regex::Regex::new(r"\(\s*[-–—]?\s*Иллюстрация\s*[-–—]?\s*\)")?;
        let illustrated = status_mark.replace_all(text, "Иллюстрация.");
        let punctuated = punctuation(&illustrated)?;
        let substituted = self.emoji_names(&punctuated);
        let typography = rewrite(
            &Regex::new(r"(?<=[а-яёА-ЯЁ])[áéóýàèòÁÉÓÝÀÈÒ]|[áéóýàèòÁÉÓÝÀÈÒ](?=[а-яёА-ЯЁ])|[ѐѝЀЍ]")?,
            &substituted,
            |hit| {
                match &hit[0] {
                    "á" | "à" => "+а",
                    "é" | "è" | "ѐ" => "+е",
                    "ó" | "ò" => "+о",
                    "ý" => "+у",
                    "Á" | "À" => "+А",
                    "É" | "È" | "Ѐ" => "+Е",
                    "Ó" | "Ò" => "+О",
                    "Ý" => "+У",
                    "ѝ" => "+и",
                    "Ѝ" => "+И",
                    _ => "",
                }
                .to_owned()
            },
        )?
        .replace(
            [
                '\u{ad}', '\u{200b}', '\u{200c}', '\u{200d}', '\u{2060}', '\u{feff}',
            ],
            "",
        );
        let accented = self.accents.replace_all(&typography, "+$1");
        let links = read_links(&accented)?;
        let mixed_codes = Self::codes(&links)?;
        let abbrev = expand_shortcuts(&mixed_codes)?;
        let expanded = numbers::expand(&abbrev, self.morph)?;
        let abbreviated = self.abbreviations(&expanded)?;
        let initials = rewrite(
            &Regex::new(
                r"(?<![\p{L}0-9])[А-ЯЁ]\.(?=\s*[А-ЯЁ](?:[а-яё]|\.))|(?<=(?:^|[^\p{L}0-9])[А-ЯЁ]\.\s?)[А-ЯЁ]\.",
            )?,
            &abbreviated,
            |hit| {
                hit[0]
                    .chars()
                    .next()
                    .and_then(letter_name)
                    .unwrap_or_default()
                    .to_owned()
            },
        )?;
        let lower = initials.to_lowercase();
        let homogenized = self
            .word
            .replace_all(&lower, |word: &Captures<'_>| homogeneous(&word[0]));
        let transliterated = self
            .latin
            .replace_all(&homogenized, |word: &Captures<'_>| transliterate(&word[0]));
        self.filter(&transliterated)
    }

    fn codes(text: &str) -> Result<String> {
        let latin_codes = Regex::new(
            r"(?<![\p{L}0-9])([A-Za-z]{1,2})(?=[0-9])|(?<=[0-9])([A-Za-z]{1,3})(?![\p{L}0-9])",
        )?;
        let latin = rewrite(&latin_codes, text, |hit| {
            let names = hit[0]
                .to_uppercase()
                .chars()
                .filter_map(|letter| lookup(LAT_LETTER_NAMES, letter))
                .collect::<Vec<_>>()
                .join(" ");
            if hit.get(1).is_some() {
                format!("{names} ")
            } else {
                format!(" {names}")
            }
        })?;
        let cyrillic_codes = Regex::new(
            r"(?<![\p{L}0-9-])([А-ЯЁ]{1,2})(?=-?[0-9])|(?<=[0-9])([А-ЯЁ]{1,2})(?!\p{L})",
        )?;
        rewrite(&cyrillic_codes, &latin, |hit| {
            let names = hit[0]
                .chars()
                .filter_map(|letter| lookup(CYR_LETTER_NAMES, letter))
                .collect::<Vec<_>>()
                .join(" ");
            if hit.get(1).is_some() {
                if hit.get(0).is_some_and(|part| {
                    latin
                        .get(part.end()..)
                        .is_some_and(|tail| tail.starts_with('-'))
                }) {
                    names
                } else {
                    format!("{names} ")
                }
            } else {
                let next_is_digit = hit.get(0).is_some_and(|part| {
                    latin
                        .get(part.end()..)
                        .is_some_and(|tail| tail.starts_with(|c: char| c.is_ascii_digit()))
                });
                if next_is_digit {
                    format!(" {names} ")
                } else {
                    format!(" {names}")
                }
            }
        })
    }

    fn abbreviations(&self, text: &str) -> Result<String> {
        let cyr = rewrite(&self.cyr_caps, text, |caps| {
            let token = &caps[0];
            if let Some(reading) = lookup(CYR_EXCEPTIONS, token) {
                reading.to_owned()
            } else {
                let vowels = token
                    .chars()
                    .filter(|&letter| "АЕЁИОУЫЭЮЯ".contains(letter))
                    .count();
                let edge = token
                    .chars()
                    .next()
                    .is_some_and(|letter| "АЕЁИОУЫЭЮЯ".contains(letter))
                    || token
                        .chars()
                        .next_back()
                        .is_some_and(|letter| "АЕЁИОУЫЭЮЯ".contains(letter));
                if vowels == 0
                    || CYR_SPELL_SET.contains(&token)
                    || (vowels == 1
                        && edge
                        && token.chars().count() == 3
                        && !token.contains(['Й', 'Ь', 'Ъ'])
                        && !EDGE_VOWEL_WORDS.contains(&token.to_lowercase().as_str()))
                {
                    spell(token, CYR_LETTER_NAMES)
                } else {
                    token.to_owned()
                }
            }
        })?;
        let cyr_lower = rewrite(&self.cyr_lower, &cyr, |caps| {
            let token = &caps[0];
            let lower = token.to_lowercase();
            let long = token.chars().count() > 2;
            let spread = lower
                .chars()
                .next()
                .is_some_and(|first| lower.chars().any(|letter| letter != first));
            if (long && LOWER_SPELL_SET.contains(&lower.as_str()))
                || ((long || token.chars().next().is_some_and(char::is_lowercase))
                    && spread
                    && !lower.contains(|letter| "аеёиоуыэюяйьъ".contains(letter))
                    && !LOWER_NOT_ABBR.contains(&lower.as_str()))
            {
                spell(&lower.to_uppercase(), CYR_LETTER_NAMES)
            } else {
                token.to_owned()
            }
        })?;
        rewrite(&self.lat_caps, &cyr_lower, |caps| {
            let token = &caps[0];
            if let Some(reading) = lookup(LAT_EXCEPTIONS, token) {
                reading.to_owned()
            } else if LAT_SPELL_SET.contains(&token)
                || !token.contains(['A', 'E', 'O', 'U'])
                || token.len() == 2
                    && ![
                        "OK", "NO", "GO", "SO", "DO", "WE", "ME", "MY", "HE", "BE", "HI", "OH",
                        "IF", "OR", "AT", "AS", "IN", "ON", "TO", "IT", "IS", "AN", "AM", "UP",
                        "OF", "BY", "CE", "BC", "AD",
                    ]
                    .contains(&token)
            {
                spell(token, LAT_LETTER_NAMES)
            } else {
                token.to_owned()
            }
        })
    }

    fn emoji_at(&self, text: &str) -> Option<(usize, &str)> {
        let first = text.chars().next()?;
        if u32::from(first) < 0x2300 && !(matches!(first, '#' | '*') || first.is_ascii_digit()) {
            None
        } else {
            (first.len_utf8()..=self.emoji_width.min(text.len()))
                .rev()
                .find_map(|length| {
                    self.emoji
                        .get(text.get(..length)?)
                        .map(|&word| (length, word))
                })
        }
    }

    pub fn emoji_names(&self, source: &str) -> String {
        let text = source.replace('\u{fe0f}', "");
        let mut remaining = text.as_str();
        let mut output = String::with_capacity(text.len());
        let mut last = None;
        std::iter::from_fn(|| {
            let letter = remaining.chars().next()?;
            if let Some((width, name)) = self.emoji_at(remaining) {
                remaining = remaining.get(width..).unwrap_or_default();
                if last != Some(name) {
                    let trimmed = output.trim_end();
                    if trimmed.ends_with(|c: char| c.is_alphanumeric() || "»)\u{22}”".contains(c))
                    {
                        output.truncate(trimmed.len());
                        output.push_str(", ");
                    } else if !output.is_empty() && !output.ends_with(char::is_whitespace) {
                        output.push(' ');
                    }
                    output.push_str(name);
                    last = Some(name);
                    let after_spaces = remaining.trim_start_matches(' ');
                    if after_spaces
                        .starts_with(|c: char| c.is_alphanumeric() || "«(\u{22}“".contains(c))
                        || self.emoji_at(after_spaces).is_some()
                    {
                        output.push_str(", ");
                        remaining = after_spaces;
                    }
                }
            } else {
                output.push(letter);
                remaining = remaining.get(letter.len_utf8()..).unwrap_or_default();
                if !letter.is_whitespace() {
                    last = None
                }
            }
            Some(())
        })
        .for_each(|()| {});
        let trimmed = output.trim_end();
        if trimmed.ends_with(',') {
            output.truncate(trimmed.len() - 1)
        }
        output
    }

    fn filter(&self, text: &str) -> Result<String> {
        let canonical = text
            .replace('—', "–")
            .replace(['‐', '‑', '‒', '⁃', '−', '﹣', '－'], "-")
            .replace('±', " плюс-минус ")
            .replace('≈', " примерно ")
            .replace('&', " и ");
        let no_parens = self
            .parentheses
            .replace_all(&canonical, |capture: &Captures<'_>| {
                capture.get(0).map_or("", |found| {
                    let before = canonical
                        .get(..found.start())
                        .and_then(|prefix| prefix.chars().next_back());
                    let after = canonical
                        .get(found.end()..)
                        .and_then(|suffix| suffix.chars().next());
                    match (before, after) {
                        (None, _) | (_, None) => "",
                        (_, Some(a)) if ".,;:!?…".contains(a) => "",
                        (Some(b), Some(a)) if ".,;:!?…–-".contains(b) || "–-".contains(a) => {
                            " "
                        }
                        (Some(_), Some(_)) => ", ",
                    }
                })
            });
        let expanded = rewrite(&self.plus, &no_parens, |_| " плюс ".to_owned())?;
        let no_quote_gap = rewrite(
            &Regex::new(r#"\s*[»”"]+(?=[.!?,;:])"#)?,
            &expanded,
            |_| String::new(),
        )?;
        let filtered = no_quote_gap
            .chars()
            .filter_map(|c| {
                if self.allowed.contains(c) {
                    Some(c)
                } else if c.is_whitespace()
                    || !c.is_alphabetic() && !('\u{300}'..='\u{36f}').contains(&c)
                {
                    Some(' ')
                } else {
                    None
                }
            })
            .collect::<String>();
        let spaces = regex::Regex::new(r"\s+")?;
        let commas = regex::Regex::new(r",(?:\s*,)+")?;
        let cleaned = commas.replace_all(&filtered, ",");
        let clipped = rewrite(&self.comma_edge, &cleaned, |_| String::new())?;
        Ok(spaces.replace_all(&clipped, " ").trim().replace(" ,", ","))
    }
}

fn names(table: &str) -> HashMap<&str, &str> {
    table
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('\t'))
        .collect()
}

fn lookup<'a, T: Copy + PartialEq>(pairs: &'a [(T, &'a str)], key: T) -> Option<&'a str> {
    pairs
        .iter()
        .find_map(|(entry, word)| (*entry == key).then_some(*word))
}

pub fn letter_name(letter: char) -> Option<&'static str> {
    let upper = letter.to_uppercase().next()?;
    lookup(CYR_LETTER_NAMES, upper).or_else(|| lookup(LAT_LETTER_NAMES, upper))
}

fn spell(word: &str, names: &[(char, &str)]) -> String {
    let mut readings = word
        .chars()
        .filter_map(|letter| lookup(names, letter))
        .collect::<Vec<_>>();
    readings.pop().map_or_else(String::new, |last| {
        let mut stressed = last.to_owned();
        if let Some(position) = last.find(|letter| "аеёиоуыэюя".contains(letter)) {
            stressed.insert(position, '+')
        }
        readings
            .into_iter()
            .chain([stressed.as_str()])
            .collect::<Vec<_>>()
            .join(" ")
    })
}

fn homogeneous(word: &str) -> String {
    let latin = word.chars().filter(char::is_ascii_alphabetic).count();
    let cyrillic = word
        .chars()
        .filter(|&c| ('а'..='я').contains(&c) || c == 'ё')
        .count();
    if latin == 1 && cyrillic > 1 {
        word.chars()
            .map(|c| match c {
                'a' => 'а',
                'c' => 'с',
                'e' => 'е',
                'o' => 'о',
                'p' => 'р',
                'x' => 'х',
                'y' => 'у',
                _ => c,
            })
            .collect()
    } else {
        word.to_owned()
    }
}

fn transliterate(word: &str) -> String {
    fn letters(rest: &str, before: Option<char>, output: &mut String) {
        if let Some((end, sound)) = DIGRAPHS
            .iter()
            .find_map(|(digraph, sound)| rest.strip_prefix(digraph).map(|end| (end, sound)))
        {
            output.push_str(sound);
            letters(
                end,
                rest.get(..rest.len() - end.len())
                    .and_then(|part| part.chars().next_back()),
                output,
            );
        } else if let Some(letter) = rest.chars().next() {
            let end = rest.get(letter.len_utf8()..).unwrap_or_default();
            let next = end.chars().next();
            let sound = match letter {
                'c' if next.is_some_and(|c| "eiy".contains(c)) => "с",
                'g' if next.is_some_and(|c| "eiy".contains(c)) => "дж",
                'y' if before.is_some()
                    && (next.is_none()
                        || before.is_some_and(|c| !"aeiou".contains(c))
                            && next.is_some_and(|c| !"aeiouy".contains(c))) =>
                {
                    "и"
                }
                'e' if before.is_none() => "э",
                _ => lookup(SINGLES, letter).unwrap_or_default(),
            };
            output.push_str(sound);
            letters(end, Some(letter), output);
        }
    }
    if let Some(fixed) = lookup(WORD_FIXES, word) {
        fixed.to_owned()
    } else if (2..=6).contains(&word.len())
        && !word.contains(['a', 'e', 'i', 'o', 'u', 'y'])
        && !LATIN_INTERJECTIONS.contains(&word)
        && word
            .chars()
            .next()
            .is_some_and(|first| word.chars().any(|letter| letter != first))
    {
        word.chars()
            .filter_map(letter_name)
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        let core = if word.len() > 2 && word.ends_with('e') && !word.ends_with("ee") {
            word.strip_suffix('e').unwrap_or(word)
        } else {
            word
        };
        let mut output = String::with_capacity(core.len().saturating_mul(2));
        if core.len() > 256 {
            core.chars()
                .filter_map(letter_name)
                .collect::<Vec<_>>()
                .join(" ")
        } else {
            letters(core, None, &mut output);
            output
        }
    }
}

fn expand_shortcuts(text: &str) -> Result<String> {
    let shortcuts = [
        (r"(?i)(?<!\p{L})т\.\s*е\.", "то есть"),
        (r"(?i)(?<!\p{L})т\.\s*д\.", "так далее"),
        (r"(?i)(?<!\p{L})т\.\s*п\.", "тому подобное"),
        (r"(?i)(?<!\p{L})т\.\s*к\.", "так как"),
        (r"(?i)(?<!\p{L})в\s+т\.\s*ч\.", "в том числе"),
        (r"(?<![\p{L}0-9]\s)(?<![\p{L}])г\.\s+(?=[А-ЯЁ])", "город "),
        (r"(?i)(?<!\p{L})ул\.\s+", "улица "),
        (r"(?i)(?<![0-9]\s)(?<!\p{L})см\.\s+", "смотри "),
        (r"(?i)(?<!\p{L})рис\.\s+", "рисунок "),
        (r"(?i)(?<!\p{L})обл\.", "область"),
        (r"(?i)(?<!\p{L})согласно п\.\s*", "согласно пункту "),
        (r"(?i)(?<!\p{L})лат\.", "латынь"),
        (r"(?i)(?<!\p{L})табл\.", "таблица"),
        (r"(?i)(?<!\p{L})до н\.\s*э\.", "до нашей эры"),
        (r"(?i)(?<!\p{L})на стр\.\s*", "на странице "),
        (r"(?i)(?<!\p{L})стр\.\s+", "страница "),
        (r"(?i)(?<=\p{L})\[[0-9]{1,4}\]", ""),
        (r":thank_you:", "спасибо"),
        (r"(?<=\p{L})\){2,}", ", улыбается, "),
        (r"(?<=\d)\s*\*\s*(?=\d)", " умножить на "),
        (r"(?<=\d)\s*=\s*(?=\d)", " равно "),
        (r"(?<!\p{L})I(?=\s+[a-z])", "ай"),
        (r"(?<!\p{L})C(?=\+\+)", "си"),
        (
            r"(?<=\p{L})\.(?=(?:wav|mp[34]|pdf|docx?|txt|epub|fb2|json|zip|apk)(?!\p{L}))",
            " точка ",
        ),
    ];
    shortcuts
        .into_iter()
        .try_fold(text.to_owned(), |sentence, (pattern, reading)| {
            rewrite(&Regex::new(pattern)?, &sentence, |_| reading.to_owned())
        })
}

fn read_links(text: &str) -> Result<String> {
    if !text.contains(['@', '/']) && !text.contains("www.") {
        Ok(text.to_owned())
    } else {
        let links = Regex::new(
            r#"(?i)(?:https?://|www ?\.)[^\s<>«»"']*[^\s<>«»"'.,;:!?)\]}/]|(?<![\w@./-])(?:[a-z0-9][a-z0-9-]*\.)+(?:com|ru|org|net|io|me|info|su|ua|by|kz|uz|de|uk|co|tv|dev|app|gov|edu|biz|pro|xyz|ai|cc|to|ly|gl|gg|fm|be|us|eu|site|online|store|blog|news)/[^\s<>«»"']*[^\s<>«»"'.,;:!?)\]}/]|[\w.+-]+@[\w-]+(?:\.[\w-]+)+"#,
        )?;
        rewrite(&links, text, |captures| {
            let url = captures[0].to_lowercase();
            let email = url.contains('@');
            let address = url
                .strip_prefix("https://")
                .or_else(|| url.strip_prefix("http://"))
                .unwrap_or(&url);
            let bare_address = address
                .strip_prefix("www.")
                .or_else(|| address.strip_prefix("www ."))
                .unwrap_or(address);
            let host = if email {
                bare_address
            } else {
                bare_address
                    .split(['/', '?', '#', ':'])
                    .next()
                    .unwrap_or(bare_address)
            };
            let domain = host
                .chars()
                .map(|c| match c {
                    '.' => " точка ".to_owned(),
                    '@' => " собака ".to_owned(),
                    '-' => " дефис ".to_owned(),
                    '_' => " нижнее подчёркивание ".to_owned(),
                    '+' => " плюс ".to_owned(),
                    letter => letter.to_string(),
                })
                .collect::<String>();
            let names = domain
                .split_whitespace()
                .map(|word| {
                    word.chars()
                        .next()
                        .filter(|c| word.len() == 1 && c.is_ascii_alphabetic())
                        .and_then(letter_name)
                        .unwrap_or(word)
                })
                .collect::<Vec<_>>()
                .join(" ");
            if email {
                names
            } else {
                format!("ссылка, {names}")
            }
        })
    }
}

pub fn symbol_name(symbol: &str) -> Option<&'static str> {
    match symbol {
        "#" => Some("решётка"),
        "@" => Some("собака"),
        "=" => Some("равно"),
        "*" => Some("звёздочка"),
        "/" => Some("косая черта"),
        "№" => Some("номер"),
        "§" => Some("параграф"),
        "%" => Some("процент"),
        "°" => Some("градус"),
        "&" => Some("амперсанд"),
        _ => None,
    }
}
