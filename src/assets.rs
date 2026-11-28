use std::{collections::BTreeMap, fs::File, io::Write, path::Path, str};

use memmap2::Mmap;
use serde::Deserialize;

use crate::error::{Error, Result};

const MAGIC: u32 = 0x5256_5342;

pub fn map(path: &Path) -> Result<Mmap> {
    let file = File::open(path)?;
    Ok(unsafe { Mmap::map(&file)? })
}

fn u32_at(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..offset.checked_add(4)?)?.try_into().ok()?,
    ))
}

fn sized_str(bytes: &[u8]) -> Option<(&str, &[u8])> {
    let (length, contents) = bytes.split_first_chunk::<2>()?;
    let (text, rest) = contents.split_at_checked(usize::from(u16::from_le_bytes(*length)))?;
    Some((str::from_utf8(text).ok()?, rest))
}

#[derive(Clone, Copy)]
pub struct Table<'a> {
    offsets: &'a [u8],
    records: &'a [u8],
}

impl<'a> Table<'a> {
    fn parse(input: &'a [u8], offset: usize) -> Result<(Self, usize)> {
        let valid = || {
            let base = offset.checked_add(3)? & !3;
            let count = usize::try_from(u32_at(input, base)?).ok()?;
            let start = base.checked_add(4)?;
            let end = start.checked_add(count.checked_mul(4)?)?;
            let data = end.checked_add(4)?;
            let limit = data.checked_add(usize::try_from(u32_at(input, end)?).ok()?)?;
            Some((
                Self {
                    offsets: input.get(start..data)?,
                    records: input.get(data..limit)?,
                },
                limit,
            ))
        };
        valid().ok_or(Error::Dictionary("invalid table bounds"))
    }

    fn record(self, index: usize) -> Option<(&'a str, &'a [u8])> {
        let start = usize::try_from(u32_at(self.offsets, index * 4)?).ok()?;
        let end = usize::try_from(u32_at(self.offsets, (index + 1) * 4)?).ok()?;
        sized_str(self.records.get(start..end)?)
    }

    pub fn get(self, word: &str) -> Option<&'a [u8]> {
        self.find(word, 0, self.offsets.len() / 4 - 1)
    }

    fn find(self, word: &str, low: usize, high: usize) -> Option<&'a [u8]> {
        if low >= high {
            None
        } else {
            let middle = usize::midpoint(low, high);
            let (key, value) = self.record(middle)?;
            match key.cmp(word) {
                std::cmp::Ordering::Less => self.find(word, middle + 1, high),
                std::cmp::Ordering::Equal => Some(value),
                std::cmp::Ordering::Greater => self.find(word, low, middle),
            }
        }
    }

    pub fn string(self, word: &str) -> Option<&'a str> {
        sized_str(self.get(word)?).map(|(text, _)| text)
    }

    pub fn integer(self, word: &str) -> Option<i64> {
        u32_at(self.get(word)?, 0).map(i64::from)
    }

    pub fn exception(self, word: &str) -> Option<(usize, Option<usize>)> {
        let entry = self.get(word)?;
        Some((
            usize::try_from(u32_at(entry, 0)?).ok()?,
            u32_at(entry, 4)
                .filter(|&position| position != u32::MAX)
                .and_then(|position| usize::try_from(position).ok()),
        ))
    }

    pub fn variants(self, word: &str) -> Option<Vec<&'a str>> {
        let (&count, bytes) = self.get(word)?.split_first()?;
        strings(bytes, usize::from(count))
    }

    pub fn phrases(self, word: &str) -> Option<Vec<[&'a str; 2]>> {
        let (length, bytes) = self.get(word)?.split_first_chunk::<2>()?;
        let count = usize::from(u16::from_le_bytes(*length));
        Some(strings(bytes, count * 2)?.as_chunks::<2>().0.to_vec())
    }

    pub fn grammar(self, word: &str, role: &str) -> Option<&'a str> {
        let (&count, bytes) = self.get(word)?.split_first()?;
        strings(bytes, usize::from(count) * 2)?
            .as_chunks::<2>()
            .0
            .iter()
            .find_map(|&[key, reading]| (key == role).then_some(reading))
    }

    pub fn restore_yo(self, word: &str) -> Option<String> {
        let lower_initial = word.chars().next()?.is_uppercase();
        let key = word
            .chars()
            .take(1)
            .flat_map(char::to_lowercase)
            .chain(word.chars().skip(1))
            .collect::<String>();
        let data = self.get(word).or_else(|| {
            lower_initial.then_some(())?;
            self.get(&key)
                .filter(|entry| entry.first().is_some_and(|flag| flag & 1 != 0))
        })?;
        let (&count, positions) = data.get(1..)?.split_first()?;
        let yo_indices = positions.get(..usize::from(count))?;
        Some(
            word.chars()
                .enumerate()
                .map(|(index, letter)| {
                    if u8::try_from(index).is_ok_and(|offset| yo_indices.contains(&offset)) {
                        if letter == 'Е' { 'Ё' } else { 'ё' }
                    } else {
                        letter
                    }
                })
                .collect(),
        )
    }
}

fn strings(bytes: &[u8], count: usize) -> Option<Vec<&str>> {
    (0..count)
        .try_fold(
            (Vec::with_capacity(count), bytes),
            |(mut result, remaining), _| {
                let (entry, tail) = sized_str(remaining)?;
                result.push(entry);
                Some((result, tail))
            },
        )
        .map(|(entries, _)| entries)
}

#[derive(Deserialize)]
pub struct Bert {
    pub cls: i64,
    pub sep: i64,
    pub pad: i64,
    pub unk: i64,
    pub homo_start: i64,
    pub homo_end: i64,
}

#[derive(Deserialize)]
pub struct Header {
    pub symbols: String,
    pub symbol_to_id: BTreeMap<char, i64>,
    pub sos: char,
    pub eos: char,
    pub alphabet: String,
    pub speakers: BTreeMap<String, i64>,
    pub bases: BTreeMap<String, String>,
    pub type2id: BTreeMap<String, i64>,
    pub wh_forms: Vec<String>,
    pub leading_fillers: Vec<String>,
    pub tag_patterns: Vec<String>,
    pub bert: Bert,
}

pub struct Models<'a> {
    pub header: Header,
    pub exceptions: Table<'a>,
    pub homographs: Table<'a>,
    pub vocabulary: Table<'a>,
    pub phrases: Table<'a>,
    pub grammar: Table<'a>,
    pub yo: Table<'a>,
}

impl<'a> Models<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        if u32_at(bytes, 0) != Some(MAGIC) {
            Err(Error::Dictionary("invalid model dictionary header"))?;
        }
        let length = u32_at(bytes, 4).ok_or(Error::Dictionary("missing model header length"))?;
        let length_bytes = usize::try_from(length)?;
        let end = 8_usize
            .checked_add(length_bytes)
            .ok_or(Error::Dictionary("model header too long"))?;
        let header: Header = serde_json::from_slice(
            bytes
                .get(8..end)
                .ok_or(Error::Dictionary("truncated model header"))?,
        )?;
        if !header.symbol_to_id.contains_key(&header.sos)
            || !header.symbol_to_id.contains_key(&header.eos)
        {
            Err(Error::Dictionary("missing start or end token"))?;
        }
        let (exceptions, homograph_start) = Table::parse(bytes, end)?;
        let (homographs, vocabulary_start) = Table::parse(bytes, homograph_start)?;
        let (vocabulary, phrase_start) = Table::parse(bytes, vocabulary_start)?;
        let (phrases, grammar_start) = Table::parse(bytes, phrase_start)?;
        let (grammar, yo_start) = Table::parse(bytes, grammar_start)?;
        let (yo, _) = Table::parse(bytes, yo_start)?;
        Ok(Self {
            header,
            exceptions,
            homographs,
            vocabulary,
            phrases,
            grammar,
            yo,
        })
    }
}

pub fn dictionary(bytes: &[u8]) -> Result<Table<'_>> {
    let length = u32_at(bytes, 0).ok_or(Error::Dictionary("missing stress dictionary header"))?;
    let start = usize::try_from(length)?
        .checked_add(4)
        .ok_or(Error::Dictionary("stress header too long"))?;
    Table::parse(bytes, start).map(|(table, _)| table)
}

pub fn compile_dictionary(input: &str, output: &mut impl Write) -> Result<()> {
    let entries = input
        .lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            (!trimmed.starts_with('#')).then_some(())?;
            let mut parts = trimmed.split_ascii_whitespace();
            Some((parts.next()?.to_lowercase(), parts.next()?.to_lowercase()))
        })
        .collect::<BTreeMap<_, _>>();

    output.write_all(b"\x07\0\0\0ruvoice\0")?;
    output.write_all(&u32::try_from(entries.len())?.to_le_bytes())?;
    let length = entries
        .iter()
        .try_fold(0_u32, |offset, (word, reading)| -> Result<_> {
            output.write_all(&offset.to_le_bytes())?;
            let record = 4
                + u32::from(u16::try_from(word.len())?)
                + u32::from(u16::try_from(reading.len())?);
            offset.checked_add(record).ok_or(Error::Dictionary(
                "stress dictionary exceeds its 32-bit offset format",
            ))
        })?;
    output.write_all(&length.to_le_bytes())?;
    entries.iter().try_for_each(|(word, reading)| {
        [word, reading].into_iter().try_for_each(|entry| {
            output.write_all(&u16::try_from(entry.len())?.to_le_bytes())?;
            Ok(output.write_all(entry.as_bytes())?)
        })
    })
}

pub fn morph_tags(bytes: &[u8], word: &str) -> u32 {
    fn locate(bytes: &[u8], hash: i64, low: usize, high: usize) -> Option<u32> {
        if low >= high {
            None
        } else {
            let middle = usize::midpoint(low, high);
            let offset = middle * 12;
            let key = i64::from_le_bytes(bytes.get(offset..offset + 8)?.try_into().ok()?);
            match key.cmp(&hash) {
                std::cmp::Ordering::Less => locate(bytes, hash, middle + 1, high),
                std::cmp::Ordering::Greater => locate(bytes, hash, low, middle),
                std::cmp::Ordering::Equal => u32_at(bytes, offset + 8),
            }
        }
    }
    let hash = word
        .to_lowercase()
        .replace('ё', "е")
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    locate(
        bytes,
        i64::from_ne_bytes(hash.to_ne_bytes()),
        0,
        bytes.len() / 12,
    )
    .unwrap_or_default()
}
