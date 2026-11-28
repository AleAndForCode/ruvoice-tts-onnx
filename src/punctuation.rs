use fancy_regex::{Captures, Regex};

use crate::error::Result;

pub fn rewrite(
    regex: &Regex,
    text: &str,
    replacement: impl Fn(&Captures<'_>) -> String,
) -> Result<String> {
    let (mut output, offset) =
        regex
            .captures_iter(text)
            .try_fold((String::new(), 0), |(mut output, offset), item| {
                let captures = item?;
                if let Some(found) = captures.get(0) {
                    output.push_str(text.get(offset..found.start()).unwrap_or_default());
                    output.push_str(&replacement(&captures));
                    Ok::<_, crate::error::Error>((output, found.end()))
                } else {
                    Ok((output, offset))
                }
            })?;
    output.push_str(text.get(offset..).unwrap_or_default());
    Ok(output)
}

pub fn punctuation(text: &str) -> Result<String> {
    let sentences = regex::Regex::new(r"[!?]{2,}")?;
    let mixed = sentences.replace_all(text, |hit: &regex::Captures<'_>| {
        let marks = &hit[0];
        if marks.contains('?') && marks.contains('!') {
            "?!"
        } else {
            marks.get(..1).unwrap_or_default()
        }
        .to_owned()
    });
    let ellipsis = regex::Regex::new(r"\.(?: ?\.){2,}")?;
    let dotted = ellipsis.replace_all(&mixed, "…");
    let spaced = [
        (r"(?<=\p{L})([.!?…])(?=[А-ЯЁ])", "$1 "),
        (r"(?<=\p{L})…(?=\p{L})", "… "),
        (r"(?<=\p{L}),(?=\p{L})", ", "),
        (r"(?<![-=<>])(?:-+>|=+>|>>)(?![>=])", " → "),
        (r"(?<=^| )[-−](?= )", "–"),
        (r"[–—]{2,}", "–"),
        (r"\s+[·•]\s+(?!\p{L}{1,3}(?!\p{L}))", ", "),
        (r"\s*[→⟶⇒➔]\s*", " – "),
    ];
    spaced
        .into_iter()
        .try_fold(dotted.into_owned(), |source, (pattern, value)| {
            rewrite(&Regex::new(pattern)?, &source, |hit| {
                if value == "$1 " {
                    format!("{} ", &hit[1])
                } else {
                    value.to_owned()
                }
            })
        })
}
