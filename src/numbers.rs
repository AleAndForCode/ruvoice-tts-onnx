use regex::{Captures, Regex};

use crate::{assets::morph_tags, error::Result, number_words::*, punctuation::rewrite};

#[derive(Clone, Copy)]
enum Case {
    Nom,
    Gen,
    Dat,
    Acc,
    Ins,
    Pre,
}

impl Case {
    const fn index(self) -> usize {
        match self {
            Self::Nom => 0,
            Self::Gen => 1,
            Self::Dat => 2,
            Self::Acc => 3,
            Self::Ins => 4,
            Self::Pre => 5,
        }
    }
}

#[derive(Clone, Copy)]
enum Gender {
    Masculine,
    Feminine,
    Neuter,
}

const MONTHS: [&str; 12] = [
    "января",
    "февраля",
    "марта",
    "апреля",
    "мая",
    "июня",
    "июля",
    "августа",
    "сентября",
    "октября",
    "ноября",
    "декабря",
];
const SCALES: [(u64, &str); 5] = [
    (1_000_000_000_000_000_000, "квинтиллион"),
    (1_000_000_000_000_000, "квадриллион"),
    (1_000_000_000_000, "триллион"),
    (1_000_000_000, "миллиард"),
    (1_000_000, "миллион"),
];

fn form<'a>(rows: &'a [&[&str]], row: u64, case: Case) -> &'a str {
    usize::try_from(row)
        .ok()
        .and_then(|index| rows.get(index))
        .and_then(|forms| forms.get(case.index()))
        .copied()
        .unwrap_or_default()
}

fn below_thousand(value: u64, case: Case, gender: Gender) -> String {
    let rest = value % 100;
    let units = if rest >= 20 { rest % 10 } else { rest };
    let digit = match (units, gender, case) {
        (1, Gender::Feminine, _) => ONE_F.get(case.index()).copied().unwrap_or_default(),
        (2, Gender::Feminine, _) => TWO_F.get(case.index()).copied().unwrap_or_default(),
        (1, Gender::Neuter, Case::Nom | Case::Acc) => "одно",
        (0, _, _) => "",
        _ => form(DIGITS, units, case),
    };
    [
        form(HUNDREDS, value / 100, case),
        form(TENS, rest / 10, case),
        digit,
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" ")
}

const fn bucket(value: u64) -> usize {
    if value % 100 >= 11 && value % 100 <= 19 {
        2
    } else if value % 10 == 1 {
        0
    } else if value % 10 >= 2 && value % 10 <= 4 {
        1
    } else {
        2
    }
}

fn cardinal(value: u64, case: Case, gender: Gender) -> String {
    if value == 0 {
        form(DIGITS, 0, case).to_owned()
    } else {
        let endings = [
            ["", "а", "у", "", "ом", "е"],
            ["а", "ов", "ам", "а", "ами", "ах"],
            ["ов", "ов", "ам", "ов", "ами", "ах"],
        ];
        let large = SCALES.iter().filter_map(|(scale, stem)| {
            let count = value / scale % 1000;
            let ending = endings.get(bucket(count))?.get(case.index())?;
            (count > 0).then(|| {
                format!(
                    "{} {stem}{ending}",
                    below_thousand(count, case, Gender::Masculine)
                )
            })
        });
        let thousands = value / 1000 % 1000;
        let thousand_word = THOUSAND_FORMS
            .get(bucket(thousands))
            .and_then(|forms| forms.get(case.index()))
            .copied()
            .unwrap_or_default();
        large
            .chain((thousands > 0).then(|| {
                format!(
                    "{} {thousand_word}",
                    below_thousand(thousands, case, Gender::Feminine)
                )
            }))
            .chain(
                (!value.is_multiple_of(1000)).then(|| below_thousand(value % 1000, case, gender)),
            )
            .collect::<Vec<_>>()
            .join(" ")
    }
}

fn ordinal(value: u64, ending: &str) -> String {
    let last = if value < 20 {
        value
    } else if value % 100 < 20 && !value.is_multiple_of(100) {
        value % 100
    } else if !value.is_multiple_of(10) {
        value % 10
    } else if !value.is_multiple_of(100) {
        value % 100
    } else if !value.is_multiple_of(1000) {
        value % 1000
    } else {
        value
    };
    let stem = match last {
        1 => "перв",
        2 => "втор",
        3 => "трет",
        4 => "четвёрт",
        5 => "пят",
        6 => "шест",
        7 => "седьм",
        8 => "восьм",
        9 => "девят",
        10 => "десят",
        11 => "одиннадцат",
        12 => "двенадцат",
        13 => "тринадцат",
        14 => "четырнадцат",
        15 => "пятнадцат",
        16 => "шестнадцат",
        17 => "семнадцат",
        18 => "восемнадцат",
        19 => "девятнадцат",
        20 => "двадцат",
        30 => "тридцат",
        40 => "сороков",
        50 => "пятидесят",
        60 => "шестидесят",
        70 => "семидесят",
        80 => "восьмидесят",
        90 => "девяност",
        100 => "сот",
        200 => "двухсот",
        300 => "трёхсот",
        400 => "четырёхсот",
        500 => "пятисот",
        600 => "шестисот",
        700 => "семисот",
        800 => "восьмисот",
        900 => "девятисот",
        1000 => "тысячн",
        2000 => "двухтысячн",
        3000 => "трёхтысячн",
        _ => "",
    };
    if stem.is_empty() {
        cardinal(value, Case::Nom, Gender::Masculine)
    } else {
        let suffix = match (ending, last) {
            ("м" | "ом" | "ем", 3) => "ьем",
            ("м" | "ом" | "ем", _) => "ом",
            ("го" | "ого" | "его", 3) => "ьего",
            ("го" | "ого" | "его", _) => "ого",
            ("му" | "ому" | "ему", 3) => "ьему",
            ("му" | "ому" | "ему", _) => "ому",
            ("я" | "ая" | "ья", 3) => "ья",
            ("я" | "ая" | "ья", _) => "ая",
            ("ю" | "ую" | "ью", 3) => "ью",
            ("ю" | "ую" | "ью", _) => "ую",
            ("е" | "ое" | "ье", 3) => "ье",
            ("е" | "ое" | "ье", _) => "ое",
            ("х" | "ых" | "их", 3) => "ьих",
            ("х" | "ых" | "их", _) => "ых",
            ("е-мн" | "ые", 3) => "ьи",
            ("е-мн" | "ые", _) => "ые",
            ("ым" | "им", 3) => "ьим",
            ("ым" | "им", _) => "ым",
            ("ей" | "ой-ж", 3) => "ьей",
            (_, 3) => "ий",
            ("ей" | "ой-ж", _) | (_, 2 | 6 | 7 | 8 | 40) => "ой",
            _ => "ый",
        };
        let prefix = if value == last {
            String::new()
        } else {
            format!("{} ", cardinal(value - last, Case::Nom, Gender::Masculine))
        };
        format!("{prefix}{stem}{suffix}")
    }
}

fn year_ending(preposition: &str, noun: &str) -> (&'static str, &'static str) {
    match noun {
        "году" if matches!(preposition, "к" | "ко") => ("му", "году"),
        "году" => ("м", "году"),
        "года" => ("го", "года"),
        "годом" => ("ым", "годом"),
        "годе" => ("м", "годе"),
        "г" if matches!(preposition, "в" | "во" | "на") => ("м", "году"),
        "г" if matches!(preposition, "к" | "ко") => ("му", "году"),
        "г" if matches!(
            preposition,
            "с" | "со" | "до" | "от" | "после" | "около" | "из"
        ) =>
        {
            ("го", "года")
        }
        _ => ("й", "год"),
    }
}

fn preceding(text: &str, start: usize) -> &str {
    text.get(..start)
        .unwrap_or_default()
        .trim_end_matches([' ', '\t', '\u{00a0}', '\u{202f}'])
        .rsplit(|letter: char| !letter.is_alphabetic())
        .next()
        .unwrap_or_default()
}

fn following(text: &str, end: usize) -> &str {
    let tail = text.get(end..).unwrap_or_default().trim_start();
    tail.get(
        ..tail
            .find(|letter: char| !letter.is_alphabetic())
            .unwrap_or(tail.len()),
    )
    .unwrap_or_default()
}

fn value(text: &str) -> Option<u64> {
    text.chars()
        .filter(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .ok()
}

fn read_digits(text: &str) -> String {
    text.chars()
        .filter_map(|letter| letter.to_digit(10))
        .map(|digit| form(DIGITS, u64::from(digit), Case::Nom))
        .collect::<Vec<_>>()
        .join(" ")
}

fn decimal(integer: u64, fraction: &str, case: Case) -> String {
    let denominator = match fraction.len() {
        1 => "десят",
        2 => "сот",
        3 => "тысячн",
        4 => "десятитысячн",
        5 => "стотысячн",
        6 => "миллионн",
        _ => "",
    };
    let numerator = cardinal(integer, case, Gender::Feminine);
    if let Some(n) = value(fraction).filter(|_| !denominator.is_empty()) {
        let whole = if bucket(integer) == 0 {
            "целая"
        } else {
            "целых"
        };
        let ending = if bucket(n) == 0 { "ая" } else { "ых" };
        format!(
            "{numerator} {whole} {} {denominator}{ending}",
            cardinal(n, case, Gender::Feminine)
        )
    } else {
        format!("{numerator} точка {}", read_digits(fraction))
    }
}

fn quantity_case(before: &str) -> Case {
    match before {
        "без" | "более" | "вроде" | "до" | "для" | "из" | "менее" | "меньше" | "больше"
        | "около" | "от" | "после" | "свыше" | "у" => Case::Gen,
        "к" | "ко" | "благодаря" | "согласно" => Case::Dat,
        "с" | "со" | "перед" | "между" | "над" => Case::Ins,
        "о" | "об" | "обо" | "при" => Case::Pre,
        "через" | "за" | "в" | "на" => Case::Acc,
        _ => Case::Nom,
    }
}

fn quantity_noun(stem: &str, forms: [&str; 3], n: u64, case: Case) -> String {
    let suffix = match case {
        Case::Nom | Case::Acc => forms.get(bucket(n)).copied().unwrap_or_default(),
        Case::Gen => {
            if bucket(n) == 0 {
                forms.get(1).copied().unwrap_or_default()
            } else {
                forms.get(2).copied().unwrap_or_default()
            }
        }
        Case::Dat => {
            if bucket(n) == 0 {
                "у"
            } else {
                "ам"
            }
        }
        Case::Ins => {
            if bucket(n) == 0 {
                "ом"
            } else {
                "ами"
            }
        }
        Case::Pre => {
            if bucket(n) == 0 {
                "е"
            } else {
                "ах"
            }
        }
    };
    format!("{stem}{suffix}")
}

pub fn expand(text: &str, morph: &[u8]) -> Result<String> {
    let formatted = standard_notation(text)?;
    let romanized = roman_numbers(&formatted)?;
    let phone_numbers = phones_and_codes(&romanized)?;
    let special = special_numbers(&phone_numbers)?;
    let year_range =
        fancy_regex::Regex::new(r"(?i)(?<![0-9])([0-9]{3,4})[–—-]([0-9]{3,4})\s+гг\.")?;
    let ranges = rewrite(&year_range, &special, |hit| {
        let left =
            value(&hit[1]).map_or_else(|| hit[1].to_owned(), |year| calendar_year(year, "м"));
        let right =
            value(&hit[2]).map_or_else(|| hit[2].to_owned(), |year| calendar_year(year, "м"));
        format!("{left} – {right} годах")
    })?;
    let years =
        Regex::new(r"(?i)\b([0-9]{3,4})(?:-([мйх]|го|му|ым))?\s+(год(?:ах|ом|а|у|е)?|г\.)")?;
    let dated = years.replace_all(&ranges, |hit: &Captures<'_>| {
        let Some(found) = hit.get(0) else {
            return String::new();
        };
        let Some(year) = value(&hit[1]) else {
            return hit[0].to_owned();
        };
        let noun = hit[3].to_lowercase();
        let next = ranges
            .get(found.end()..)
            .and_then(|rest| rest.chars().next());
        if noun != "г." && next.is_some_and(char::is_alphabetic) {
            hit[0].to_owned()
        } else {
            let before = preceding(&ranges, found.start()).to_lowercase();
            let after = ranges.get(found.end()..).unwrap_or_default().trim_start();
            let (ending, word) = if noun == "г." && MONTHS.contains(&before.as_str()) {
                ("го", "года")
            } else if noun == "г." && after.starts_with("до нашей эры") {
                ("й", "год")
            } else if noun == "годах" {
                ("х", "годах")
            } else {
                year_ending(&before, noun.trim_end_matches('.'))
            };
            let specified = hit.get(2).map_or(ending, |part| part.as_str());
            let punct = if noun.ends_with('.')
                && (after.is_empty() || after.starts_with(char::is_uppercase))
            {
                "."
            } else {
                ""
            };
            format!("{} {word}{punct}", calendar_year(year, specified))
        }
    });
    let calendar =
        Regex::new(r"\b(\d{1,2})[./](\d{1,2})[./](\d{2}|\d{4})\b|\b(\d{4})-(\d{2})-(\d{2})\b")?;
    let calendar_words = calendar.replace_all(&dated, |hit: &Captures<'_>| {
        let date = if hit.get(1).is_some() {
            [1, 2, 3]
        } else {
            [6, 5, 4]
        };
        let parts = date.map(|index| hit.get(index).and_then(|part| value(part.as_str())));
        let [Some(day), Some(month), Some(year)] = parts else {
            return hit[0].to_owned();
        };
        let month_name = usize::try_from(month)
            .ok()
            .and_then(|part| part.checked_sub(1))
            .and_then(|index| MONTHS.get(index));
        month_name.filter(|_| (1..=31).contains(&day)).map_or_else(
            || hit[0].to_owned(),
            |name| {
                format!(
                    "{} {name} {} года",
                    ordinal(day, "го"),
                    calendar_year(year, "го")
                )
            },
        )
    });
    let short = fancy_regex::Regex::new(r"(?<![\d.])([0-9]{2})\.([0-9]{2})(?![0-9]|\.[0-9])")?;
    let short_dates = rewrite(&short, &calendar_words, |hit| {
        let day = value(&hit[1]).filter(|day| (1..=31).contains(day));
        let month = value(&hit[2])
            .and_then(|n| usize::try_from(n).ok())
            .and_then(|n| n.checked_sub(1))
            .and_then(|n| MONTHS.get(n));
        let standalone = hit.get(0).is_some_and(|part| {
            calendar_words.trim().trim_end_matches('.').trim() == part.as_str()
        });
        match (standalone, day, month) {
            (true, Some(d), Some(m)) => format!("{} {m}", ordinal(d, "го")),
            _ => hit[0].to_owned(),
        }
    })?;
    let date_range = Regex::new(&format!(
        r"(?i)\b([0-9]{{1,2}})(?:[–—-]|\s+по\s+)([0-9]{{1,2}})\s+({})\b",
        MONTHS.join("|")
    ))?;
    let day_ranges = date_range.replace_all(&short_dates, |hit: &Captures<'_>| {
        let (Some(first), Some(second)) = (value(&hit[1]), value(&hit[2])) else {
            return hit[0].to_owned();
        };
        if first > 31 || second > 31 {
            hit[0].to_owned()
        } else {
            let first_word = preceding(&short_dates, hit.get(0).map_or(0, |found| found.start()));
            let lead_in = if matches!(first_word, "с" | "со") {
                ""
            } else {
                "с "
            };
            format!(
                "{lead_in}{} по {} {}",
                ordinal(first, "го"),
                ordinal(second, "е"),
                &hit[3]
            )
        }
    });
    let date_words = Regex::new(&format!(r"(?i)\b([0-9]{{1,2}})\s+({})\b", MONTHS.join("|")))?;
    let spoken_dates = date_words.replace_all(&day_ranges, |hit: &Captures<'_>| {
        let Some(found) = hit.get(0) else {
            return String::new();
        };
        let before = preceding(&day_ranges, found.start()).to_lowercase();
        let after = following(&day_ranges, found.end()).to_lowercase();
        let suffix = match before.as_str() {
            "с" | "со" | "до" | "после" | "от" | "около" => "го",
            "к" | "ко" => "му",
            _ if after.starts_with("тысяч") || after.starts_with("две") => "го",
            _ => "е",
        };
        value(&hit[1])
            .filter(|day| (1..=31).contains(day))
            .map_or_else(
                || hit[0].to_owned(),
                |day| format!("{} {}", ordinal(day, suffix), &hit[2]),
            )
    });
    let times = Regex::new(r"\b([0-9]{1,2}):([0-9]{2})(?::([0-9]{2})(?:[.,]([0-9]+))?)?\b")?;
    let spoken_times = times.replace_all(&spoken_dates, |hit: &Captures<'_>| {
        let Some(found) = hit.get(0) else {
            return String::new();
        };
        let (Some(hour), Some(minute)) = (value(&hit[1]), value(&hit[2])) else {
            return hit[0].to_owned();
        };
        if hour > 23 || minute > 59 {
            hit[0].to_owned()
        } else {
            let before = preceding(&spoken_dates, found.start()).to_lowercase();
            let after = following(&spoken_dates, found.end()).to_lowercase();
            let case = quantity_case(&before);
            let first = cardinal(hour, case, Gender::Masculine);
            let seconds = hit.get(3).and_then(|part| value(part.as_str()));
            if seconds.is_some()
                || ["в", "до", "к", "ко", "после", "около", "с"].contains(&before.as_str())
                || ["утра", "вечера", "ночи", "дня"].contains(&after.as_str())
            {
                let hours = quantity_noun("час", ["", "а", "ов"], hour, case);
                let minutes = feminine_quantity("минут", minute, case);
                let second_reading = seconds.map_or_else(String::new, |n| {
                    hit.get(4).map_or_else(
                        || format!(" {}", feminine_quantity("секунд", n, case)),
                        |fraction| format!(" {} секунды", decimal(n, fraction.as_str(), case)),
                    )
                });
                let minute_reading = if minute == 0 && seconds.is_none() {
                    String::new()
                } else {
                    format!(" {minutes}")
                };
                format!("{first} {hours}{minute_reading}{second_reading}")
            } else {
                let minutes = cardinal(minute, case, Gender::Masculine);
                format!(
                    "{first} {}{minutes}",
                    if minute < 10 { "ноль " } else { "" }
                )
            }
        }
    });
    let numerals = fancy_regex::Regex::new(
        r"(?i)([№§$€₽]\s*)?((?<![\p{L}\d])[-−])?([0-9]+(?:[ \u{00a0}\u{202f}][0-9]{3}\b)*)(?:[.,]([0-9]+))?(?:-(м|й|го|му|ый|ой|ий|ая|я|ю|е|ые|х|ом|ого|ым|им|ую|ое)\b)?(?:\s*(°\s*[cfсф]|[%°$€₽]|км/ч\b|км\b|кг\b|мм\b|см\b|мл\b|млн\b|млрд\b|руб\.|коп\.|тыс\.\s*руб\.|мин\.?(?!\p{L})|[лгв](?!\p{L})|м/сек\.?))?",
    )?;
    rewrite(&numerals, &spoken_times, |hit| {
        let Some(found) = hit.get(0) else {
            return String::new();
        };
        let Some(n) = value(&hit[3]) else {
            return read_digits(&hit[3]);
        };
        let prefix = hit.get(1).map_or("", |part| part.as_str().trim());
        let raw_unit = hit.get(6).map_or("", |part| part.as_str());
        let tail = raw_unit.to_lowercase();
        let before = preceding(&spoken_times, found.start()).to_lowercase();
        let after = following(&spoken_times, found.end()).to_lowercase();
        let range = spoken_times
            .get(..found.start())
            .unwrap_or_default()
            .trim_end()
            .trim_end_matches(['-', '–', '—']);
        let pair = range
            .trim_end()
            .rsplit_once(|letter: char| !letter.is_ascii_digit());
        let case = if matches!(prefix, "№" | "§") {
            Case::Nom
        } else if before.is_empty()
            && spoken_times
                .get(..found.start())
                .is_some_and(|part| part.ends_with(['-', '–', '—']))
        {
            pair.filter(|(_, digits)| !digits.is_empty())
                .map_or(Case::Nom, |(initial, _)| {
                    quantity_case(&preceding(initial, initial.len()).to_lowercase())
                })
        } else if before == "и"
            && range.rsplit_once("между ").is_some_and(|(_, rhs)| {
                rhs.chars()
                    .all(|c| c.is_ascii_digit() || c.is_whitespace() || c == 'и')
            })
        {
            Case::Ins
        } else if matches!(before.as_str(), "в" | "во")
            && matches!(tail.as_str(), "г" | "км" | "кг")
        {
            Case::Pre
        } else if before.is_empty()
            && morph_tags(morph, &after) & (1 << 11) != 0
            && after.ends_with(['у', 'ю'])
        {
            Case::Acc
        } else {
            quantity_case(&before)
        };
        let gender = if (tail.is_empty() && morph_tags(morph, &after) & 0x70 == 0x20)
            || tail.starts_with("мин")
            || before == "от"
                && spoken_times
                    .get(found.end()..)
                    .is_some_and(|rest| rest.starts_with(" до ") && rest.contains(" мин"))
        {
            Gender::Feminine
        } else if tail.is_empty() && morph_tags(morph, &after) & 0x70 == 0x40 {
            Gender::Neuter
        } else {
            Gender::Masculine
        };
        let reading = if before == "глава"
            && let Some((chapter, readers)) = hit[3].split_once(' ')
            && let (Some(chapter_number), Some(reader_count)) = (value(chapter), value(readers))
        {
            format!(
                "{} {}",
                cardinal(chapter_number, Case::Nom, Gender::Masculine),
                cardinal(reader_count, Case::Nom, Gender::Masculine)
            )
        } else if matches!(
            after.as_str(),
            "век" | "веке" | "века" | "веком" | "класса" | "классе"
        ) && hit.get(5).is_none()
        {
            ordinal(
                n,
                match after.as_str() {
                    "веке" | "классе" => "м",
                    "века" | "класса" => "го",
                    "веком" => "ым",
                    _ => "й",
                },
            )
        } else if matches!(before.as_str(), "глава" | "часть" | "книга" | "серия")
            && hit.get(5).is_none()
        {
            ordinal(n, "я")
        } else if let Some(ending) = hit.get(5) {
            if ending.as_str() == "х" && matches!(case, Case::Gen) && n < 10 {
                cardinal(n, case, gender)
            } else {
                ordinal(
                    n,
                    if ending.as_str() == "е" && matches!(after.as_str(), "годы" | "гг") {
                        "е-мн"
                    } else {
                        ending.as_str()
                    },
                )
            }
        } else if let Some(fraction) = hit.get(4) {
            decimal(n, fraction.as_str(), case)
        } else if (hit[3].starts_with('0') && hit[3].len() > 1)
            || (!hit[3].contains(char::is_whitespace) && hit[3].len() >= 13)
            || before == "код" && (4..=8).contains(&hit[3].len())
        {
            read_digits(&hit[3])
        } else {
            cardinal(n, case, gender)
        };
        let unit = match (prefix, tail.as_str()) {
            (_, "%") => quantity_noun("процент", ["", "а", "ов"], n, case),
            (_, "°") => quantity_noun("градус", ["", "а", "ов"], n, case),
            ("$", _) | (_, "$") => quantity_noun("доллар", ["", "а", "ов"], n, case),
            ("₽", _) | (_, "₽" | "руб.") => quantity_noun("рубл", ["ь", "я", "ей"], n, case),
            ("€", _) | (_, "€") => "евро".to_owned(),
            (_, "г") => quantity_noun("грамм", ["", "а", "ов"], n, case),
            (_, "в") if raw_unit == "В" => quantity_noun("вольт", ["", "а", ""], n, case),
            (_, "л") => quantity_noun(
                "литр",
                ["", "а", "ов"],
                fraction_noun(n, hit.get(4).is_some()),
                case,
            ),
            (_, "мин" | "мин.") => feminine_unit("минут", n, case),
            (_, "м/сек" | "м/сек.") => format!(
                "{} в секунду",
                quantity_noun("метр", ["", "а", "ов"], n, case)
            ),
            (_, "тыс. руб.") => "тысяч рублей".to_owned(),
            (_, "°c" | "°с") => format!(
                "{} цельсия",
                quantity_noun("градус", ["", "а", "ов"], n, case)
            ),
            (_, "°f" | "°ф") => format!(
                "{} по фаренгейту",
                quantity_noun("градус", ["", "а", "ов"], n, case)
            ),
            (_, "коп.") => ["копейка", "копейки", "копеек"]
                .get(bucket(n))
                .copied()
                .unwrap_or_default()
                .to_owned(),
            (_, "км/ч") => format!(
                "{} в час",
                quantity_noun(
                    "километр",
                    ["", "а", "ов"],
                    fraction_noun(n, hit.get(4).is_some()),
                    case
                )
            ),
            (_, "км") => quantity_noun("километр", ["", "а", "ов"], n, case),
            (_, "кг") => quantity_noun("килограмм", ["", "а", "ов"], n, case),
            (_, "мм") => quantity_noun("миллиметр", ["", "а", "ов"], n, case),
            (_, "см") => quantity_noun("сантиметр", ["", "а", "ов"], n, case),
            (_, "мл") => quantity_noun("миллилитр", ["", "а", "ов"], n, case),
            (_, "млн") => quantity_noun("миллион", ["", "а", "ов"], n, case),
            (_, "млрд") => quantity_noun("миллиард", ["", "а", "ов"], n, case),
            _ => String::new(),
        };
        let sign = if hit.get(2).is_some() {
            "минус "
        } else {
            ""
        };
        let label = match prefix {
            "№" => "номер ",
            "§" => "параграф ",
            _ => "",
        };
        if unit.is_empty() {
            let original_unit = if raw_unit.is_empty() { "" } else { raw_unit };
            if original_unit.is_empty() {
                format!("{label}{sign}{reading}")
            } else {
                format!("{label}{sign}{reading} {original_unit}")
            }
        } else {
            let after_unit = spoken_times
                .get(found.end()..)
                .unwrap_or_default()
                .trim_start();
            let terminal = if raw_unit.ends_with('.')
                && !matches!(tail.as_str(), "руб." | "коп.")
                && (after_unit.is_empty() || after_unit.starts_with(char::is_uppercase))
            {
                "."
            } else {
                ""
            };
            format!("{label}{sign}{reading} {unit}{terminal}")
        }
    })
}

fn fraction_noun(value: u64, fraction: bool) -> u64 {
    if fraction { 2 } else { value }
}

fn calendar_year(year: u64, ending: &str) -> String {
    let reading = ordinal(year, ending);
    reading
        .strip_prefix("одна тысяча")
        .map_or_else(|| reading.clone(), |tail| format!("тысяча{tail}"))
}

fn feminine_unit(stem: &str, n: u64, case: Case) -> String {
    let suffix = match (case, bucket(n)) {
        (Case::Nom | Case::Acc, 0) => {
            if matches!(case, Case::Nom) {
                "а"
            } else {
                "у"
            }
        }
        (Case::Nom | Case::Acc, 1) | (Case::Gen, 0) => "ы",
        (Case::Nom | Case::Acc | Case::Gen, _) => "",
        (Case::Dat | Case::Pre, 0) => "е",
        (Case::Ins, 0) => "ой",
        (Case::Dat, _) => "ам",
        (Case::Ins, _) => "ами",
        (Case::Pre, _) => "ах",
    };
    format!("{stem}{suffix}")
}

fn feminine_quantity(stem: &str, n: u64, case: Case) -> String {
    format!(
        "{} {}",
        cardinal(n, case, Gender::Feminine),
        feminine_unit(stem, n, case)
    )
}

fn standard_notation(text: &str) -> Result<String> {
    let notation = [
        (r"(?i)(?<=\d\s)гр\.\s*[cс]\.(?=\s*$|\s+[А-ЯЁ])", "°C."),
        (r"(?i)(?<=\d\s)гр\.\s*[cс]\.?", "°C"),
        (
            r"(?i)(?<=\d\s)мм\s*рт\.\s*ст\.",
            "миллиметров ртутного столба",
        ),
        (r"(?i)(?<=\d\s)дек\.", "декабря"),
        (r"(?i)(?<=\d\s)сент\.", "сентября"),
        (r"(?i)(?<=\d\s)нояб\.", "ноября"),
        (r"(?i)(?<=\d\s)февр\.", "февраля"),
        (r"(?i)(?<=\d)(?:-ти)(?=\s+км)", ""),
        (r"(?i)(?<=\d)\s*—\s*(?=\d)", "–"),
    ];
    notation
        .into_iter()
        .try_fold(text.to_owned(), |spoken, (pattern, reading)| {
            rewrite(&fancy_regex::Regex::new(pattern)?, &spoken, |_| {
                reading.to_owned()
            })
        })
}

fn special_numbers(text: &str) -> Result<String> {
    let version = Regex::new(r"(?i)\b(версия|пункт)\s+([0-9]+(?:\.[0-9]+){2,})")?;
    let versions = version.replace_all(text, |hit: &Captures<'_>| {
        let number = hit[2]
            .split('.')
            .filter_map(value)
            .map(|n| cardinal(n, Case::Nom, Gender::Masculine))
            .collect::<Vec<_>>()
            .join(" точка ");
        format!("{} {number}", &hit[1])
    });
    let anniversary = Regex::new(r"(?i)\b([0-9]+)-(летн|метров|километров)([а-яё]+)")?;
    let joined = anniversary.replace_all(&versions, |hit: &Captures<'_>| {
        value(&hit[1]).map_or_else(
            || hit[0].to_owned(),
            |n| {
                let joined_number = cardinal(n, Case::Gen, Gender::Masculine)
                    .replace(' ', "")
                    .replace("одного", "одно")
                    .replace("стадвадцати", "стодвадцати");
                format!("{joined_number}{}{}", &hit[2], &hit[3])
            },
        )
    });
    let percent_adjective = Regex::new(r"\b([0-9]+)\s*%-(н[а-яё]+)")?;
    let percentages = percent_adjective.replace_all(&joined, |hit: &Captures<'_>| {
        value(&hit[1]).map_or_else(
            || hit[0].to_owned(),
            |n| {
                let count = cardinal(n, Case::Gen, Gender::Masculine)
                    .replace(' ', "")
                    .replace("одного", "одно");
                format!("{count}процент{}", &hit[2])
            },
        )
    });
    let spoons = Regex::new(r"(?i)\b([0-9]+(?:[.,/][0-9]+)?)\s+(ч|ст)\.\s*л\.?(?:\s|$)")?;
    let spoonfuls = spoons.replace_all(&percentages, |hit: &Captures<'_>| {
        let n = &hit[1];
        let part = hit[0]
            .chars()
            .next_back()
            .filter(|c| c.is_whitespace())
            .map_or_else(String::new, |c| c.to_string());
        let reading = if n.contains([',', '.', '/']) {
            if &hit[2].to_lowercase() == "ч" {
                "чайной ложки"
            } else {
                "столовой ложки"
            }
        } else {
            let forms = if &hit[2].to_lowercase() == "ч" {
                ["чайная ложка", "чайные ложки", "чайных ложек"]
            } else {
                ["столовая ложка", "столовые ложки", "столовых ложек"]
            };
            forms
                .get(value(n).map_or(2, bucket))
                .copied()
                .unwrap_or_default()
        };
        let quantity = if n.contains([',', '.', '/']) {
            n.to_owned()
        } else {
            value(n).map_or_else(
                || n.to_owned(),
                |v| cardinal(v, Case::Nom, Gender::Feminine),
            )
        };
        format!("{quantity} {reading}{part}")
    });
    let fraction =
        fancy_regex::Regex::new(r"(?<![0-9/.])([0-9]{1,4})/([0-9]{1,4})(?![0-9/]|\.[0-9])")?;
    rewrite(&fraction, &spoonfuls, |hit| {
        let (Some(numerator), Some(denominator)) = (value(&hit[1]), value(&hit[2])) else {
            return hit[0].to_owned();
        };
        if numerator < denominator && denominator < 100 {
            let first = cardinal(
                numerator,
                Case::Nom,
                if numerator == 1 {
                    Gender::Feminine
                } else {
                    Gender::Masculine
                },
            );
            format!(
                "{first} {}",
                ordinal(denominator, if numerator == 1 { "я" } else { "х" })
            )
        } else {
            format!(
                "{} дробь {}",
                cardinal(numerator, Case::Nom, Gender::Masculine),
                cardinal(denominator, Case::Nom, Gender::Masculine)
            )
        }
    })
}

fn roman_numbers(text: &str) -> Result<String> {
    let roman = fancy_regex::Regex::new(
        r"(?<![\p{L}0-9])([IVXLCDMХ]{1,10}|(?i:iv|iii|vii|viii|ix|vi|ii|iv|x|xi|xii|xiii|xiv|xv))(?:(\s+)(века?|веке|веков|в\.))?(?![\p{L}0-9])",
    )?;
    rewrite(&roman, text, |hit| {
        let before = hit
            .get(0)
            .map_or("", |found| preceding(text, found.start()));
        let token = hit[1].to_uppercase().replace('Х', "X");
        let figures = |c| match c {
            'I' => 1,
            'V' => 5,
            'X' => 10,
            'L' => 50,
            'C' => 100,
            'D' => 500,
            'M' => 1000,
            _ => 0,
        };
        let number = token
            .chars()
            .rev()
            .map(figures)
            .fold((0_i32, 0), |(total, last), digit| {
                (
                    if digit < last {
                        total - digit
                    } else {
                        total + digit
                    },
                    digit.max(last),
                )
            })
            .0;
        let context = before.to_lowercase();
        let chapter = ["глава", "часть", "книга", "серия"].contains(&context.as_str());
        let proper_name = before.starts_with(char::is_uppercase)
            && !before.chars().all(char::is_uppercase)
            && !["Windows", "Mac", "Размер", "Видео"].contains(&before);
        let century = hit.get(3).map_or("", |group| group.as_str());
        if let Ok(n) = u64::try_from(number)
            && n > 0
            && (chapter || proper_name || !century.is_empty())
        {
            let suffix = if chapter {
                "я"
            } else {
                match century {
                    "веке" => "м",
                    "века" => "го",
                    "веков" => "х",
                    _ => "й",
                }
            };
            let reading = ordinal(n, suffix);
            if century.is_empty() {
                reading
            } else {
                format!(
                    "{reading} {}",
                    if century == "в." { "век" } else { century }
                )
            }
        } else {
            hit[0].to_owned()
        }
    })
}

#[derive(Clone, Copy)]
struct PhoneGroup<'a> {
    digits: &'a str,
    start: usize,
    end: usize,
}

fn phone_code_length(digits: &str) -> usize {
    const TWO_DIGIT: &[&str] = &[
        "20", "27", "30", "31", "32", "33", "34", "36", "39", "40", "41", "43", "44", "45", "46",
        "47", "48", "49", "51", "52", "53", "54", "55", "56", "57", "58", "60", "61", "62", "63",
        "64", "65", "66", "81", "82", "84", "86", "90", "91", "92", "93", "94", "95", "98",
    ];
    if digits.starts_with(['1', '7']) {
        1
    } else if digits
        .get(..2)
        .is_some_and(|code| TWO_DIGIT.contains(&code))
    {
        2
    } else {
        3
    }
}

fn national_length(code: &str) -> Option<usize> {
    match code {
        "7" => Some(10),
        "373" | "374" | "993" => Some(8),
        "375" | "380" | "992" | "994" | "995" | "996" | "998" => Some(9),
        _ => None,
    }
}

fn chunks<'a>(digits: &'a str, widths: &[usize]) -> Vec<&'a str> {
    let (mut pieces, offset) = widths
        .iter()
        .fold((Vec::new(), 0), |(mut parts, start), width| {
            let end = start + width;
            parts.extend(digits.get(start..end));
            (parts, end)
        });
    pieces.extend(digits.get(offset..).filter(|rest| !rest.is_empty()));
    pieces
}

fn phone_split(group: &str) -> Vec<&str> {
    match group.len() {
        0..=3 => vec![group],
        4 => chunks(group, &[2, 2]),
        5 => chunks(group, &[3, 2]),
        6 => chunks(group, &[2, 2, 2]),
        7 => chunks(group, &[3, 2, 2]),
        _ => group
            .get(..3)
            .into_iter()
            .chain(group.get(3..).into_iter().flat_map(phone_split))
            .collect(),
    }
}

fn phone_national<'a>(code: &str, groups: &[&'a str]) -> Vec<&'a str> {
    if let [digits] = groups {
        match digits.len() {
            10 => chunks(digits, &[3, 3, 2, 2]),
            9 if matches!(code, "995" | "996") => chunks(digits, &[3, 2, 2, 2]),
            9 => chunks(digits, &[2, 3, 2, 2]),
            8 => chunks(digits, &[2, 2, 2, 2]),
            _ => phone_split(digits),
        }
    } else {
        groups.iter().flat_map(|group| phone_split(group)).collect()
    }
}

fn phone_parts<'a>(
    groups: &[PhoneGroup<'a>],
    source: &'a str,
    plus: bool,
    parens: bool,
) -> Option<Vec<&'a str>> {
    let (first, following) = groups.split_first()?;
    let lengths = groups
        .iter()
        .map(|group| group.digits.len())
        .collect::<Vec<_>>();
    let total = lengths.iter().sum::<usize>();
    let initial = first.digits;
    let country = if plus && initial.len() > 3 {
        initial.get(..phone_code_length(initial))?
    } else {
        initial
    };
    let rest = following.iter().map(|group| group.digits);
    if plus {
        if !(8..=15).contains(&total)
            || national_length(country).is_some_and(|length| total - country.len() != length)
            || national_length(country).is_none()
                && !parens
                && groups.len() > 2
                && following.iter().all(|group| group.digits.len() == 3)
        {
            None
        } else {
            let national = initial
                .strip_prefix(country)
                .filter(|digits| !digits.is_empty())
                .into_iter()
                .chain(rest)
                .collect::<Vec<_>>();
            Some(
                std::iter::once(country)
                    .chain(phone_national(country, &national))
                    .collect(),
            )
        }
    } else if total == 11
        && initial.starts_with(['7', '8'])
        && (initial.len() == 1
            || parens
            || groups.len() == 1
                && (!initial
                    .get(1..)
                    .is_some_and(|digits| digits.starts_with('0'))
                    || initial.starts_with('8')
                        && !initial
                            .get(2..)
                            .is_some_and(|digits| digits.starts_with('0'))))
    {
        let national = initial
            .get(1..)
            .filter(|digits| !digits.is_empty())
            .into_iter()
            .chain(rest)
            .collect::<Vec<_>>();
        Some(
            initial
                .get(..1)
                .into_iter()
                .chain(phone_national("", &national))
                .collect(),
        )
    } else if initial.len() == 3 && national_length(initial) == Some(total - 3) && groups.len() >= 3
    {
        Some(
            std::iter::once(initial)
                .chain(phone_national(initial, &rest.collect::<Vec<_>>()))
                .collect(),
        )
    } else if groups.len() == 1
        && total == 12
        && initial.get(..3).and_then(national_length) == Some(9)
    {
        let code = initial.get(..3)?;
        Some(
            std::iter::once(code)
                .chain(phone_national(code, &[initial.get(3..)?]))
                .collect(),
        )
    } else if total == 10
        && (parens
            || initial.starts_with('0') && groups.len() >= 3
            || lengths == [3, 3, 2, 2]
            || lengths == [3, 3, 4])
    {
        Some(phone_national(
            "",
            &groups.iter().map(|group| group.digits).collect::<Vec<_>>(),
        ))
    } else if matches!(lengths.as_slice(), [1..=3, 2, 2])
        && groups.windows(2).all(|pair| {
            let [start, end] = pair else { return false };
            source
                .get(start.end..end.start)
                .is_some_and(|gap| !gap.is_empty() && gap.chars().all(|c| "-‐‑‒–—".contains(c)))
        })
    {
        Some(groups.iter().map(|group| group.digits).collect())
    } else {
        None
    }
}

fn phone_candidate(text: &str, digits: &Regex) -> String {
    let groups = digits
        .find_iter(text)
        .map(|group| PhoneGroup {
            digits: group.as_str(),
            start: group.start(),
            end: group.end(),
        })
        .collect::<Vec<_>>();
    let dotted = |index: usize| {
        index
            .checked_sub(1)
            .and_then(|prior| text.get(groups.get(prior)?.end..groups.get(index)?.start))
            == Some(".")
    };
    let mut cursor = 0;
    let mut output = String::new();
    (0..groups.len()).for_each(|start| {
        if start >= cursor
            && !dotted(start)
            && let Some((end, front, tail, with_plus, parts)) = (start + 1
                ..=groups.len().min(start + 9))
                .rev()
                .filter(|&end| !dotted(end))
                .find_map(|end| {
                    let first = groups.get(start)?;
                    let last = groups.get(end - 1)?;
                    let is_plus = start == 0 && text.starts_with('+');
                    let front = if is_plus {
                        0
                    } else if text.get(..first.start)?.ends_with('(') {
                        first.start - 1
                    } else {
                        first.start
                    };
                    let tail = if text.get(last.end..)?.starts_with(')') {
                        last.end + 1
                    } else {
                        last.end
                    };
                    let span = text.get(front..tail)?;
                    let opens = span.matches('(').count();
                    (opens <= 1 && opens == span.matches(')').count()).then_some(())?;
                    let parts = phone_parts(groups.get(start..end)?, text, is_plus, opens == 1)?;
                    Some((end, front, tail, is_plus, parts))
                })
        {
            let offset = cursor
                .checked_sub(1)
                .and_then(|index| groups.get(index))
                .map_or(0, |entry| {
                    if text
                        .get(entry.end..)
                        .is_some_and(|suffix| suffix.starts_with(')'))
                    {
                        entry.end + 1
                    } else {
                        entry.end
                    }
                });
            output.push_str(text.get(offset..front).unwrap_or_default());
            if with_plus {
                output.push_str("плюс ");
            }
            output.push_str(
                &parts
                    .into_iter()
                    .map(|group| {
                        let remaining = group.trim_start_matches('0');
                        let leading = group.len() - remaining.len();
                        std::iter::repeat_n("ноль".to_owned(), leading)
                            .chain(
                                value(remaining).map(|n| cardinal(n, Case::Nom, Gender::Masculine)),
                            )
                            .collect::<Vec<_>>()
                            .join(" ")
                    })
                    .collect::<Vec<_>>()
                    .join(", "),
            );
            cursor = end;
            if end == groups.len() {
                output.push_str(text.get(tail..).unwrap_or_default());
            }
        }
    });
    if cursor == 0 {
        text.to_owned()
    } else {
        if cursor < groups.len()
            && let Some(last) = groups.get(cursor - 1)
        {
            let rest = text.get(last.end..).unwrap_or_default();
            output.push_str(rest.strip_prefix(')').unwrap_or(rest));
        }
        output
    }
}

fn phones_and_codes(text: &str) -> Result<String> {
    let card = fancy_regex::Regex::new(
        r"(?<![\d.,])(\d{4})([ -])(\d{4})\2(\d{4})\2(\d{4})(?:\2(\d{1,3}))?(?![\d.,]\d|\d)",
    )?;
    let cards = rewrite(&card, text, |hit| {
        [1, 3, 4, 5, 6]
            .into_iter()
            .filter_map(|index| hit.get(index))
            .map(|group| read_digits(group.as_str()))
            .collect::<Vec<_>>()
            .join(", ")
    })?;
    let after_code = fancy_regex::Regex::new(
        r"(?i)(?<![\p{L}0-9])((?:пин-?код|код|пароль|pin|cvc2?|cvv2?|otp|code|passcode|инн|снилс)(?!\p{L})[^0-9.!?\n]{0,40}?)(?<![\p{L}\d,.])([0-9]{2,4}(?:[ -][0-9]{2,4}){1,3}|[0-9]{3,12})(?![0-9]|[.,:]\d|\s*(?:%|₽|\$|€|°|руб|г\.|год|лет|шт|мин|сек|час|раз|км|кг))",
    )?;
    let codes = rewrite(&after_code, &cards, |hit| {
        let digits = &hit[2];
        let groups = if digits.contains(['-', ' ']) {
            digits
                .split(['-', ' '])
                .filter(|chunk| !chunk.is_empty())
                .collect::<Vec<_>>()
        } else {
            match digits.len() {
                4 => chunks(digits, &[2, 2]),
                7 => chunks(digits, &[3, 2, 2]),
                10 => chunks(digits, &[3, 3, 2, 2]),
                _ => {
                    let sizes = vec![3; digits.len() / 3];
                    chunks(digits, &sizes)
                }
            }
        };
        format!(
            "{}{}",
            &hit[1],
            groups
                .into_iter()
                .map(read_digits)
                .collect::<Vec<_>>()
                .join(", ")
        )
    })?;
    let candidates = fancy_regex::Regex::new(
        r"(?<![\p{L}0-9+\-‐-—.,/])(?:\+ ?)?\(?[0-9][0-9()     \-‐-—.]*[0-9](?![\p{L}0-9])",
    )?;
    let digits = Regex::new("[0-9]+")?;
    rewrite(&candidates, &codes, |hit| phone_candidate(&hit[0], &digits))
}
