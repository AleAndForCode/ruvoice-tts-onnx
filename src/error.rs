use std::{io, num::TryFromIntError, process::ExitStatus, str::Utf8Error};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Utf8(#[from] Utf8Error),
    #[error(transparent)]
    Integer(#[from] TryFromIntError),
    #[error(transparent)]
    Regex(#[from] regex::Error),
    #[error("invalid dictionary rule {pattern}")]
    RuleRegex {
        pattern: String,
        source: fancy_regex::Error,
    },
    #[error(transparent)]
    Lookaround(#[from] fancy_regex::Error),
    #[error("invalid binary dictionary: {0}")]
    Dictionary(&'static str),
    #[error("unknown voice: {0}")]
    Voice(String),
    #[error("provide Russian text on stdin")]
    EmptyInput,
    #[error("input contained no speakable text")]
    Unspeakable,
    #[error(
        "expected ASSETS --list-voices, ASSETS VOICE ENGINE MODELS THREADS, or --compile-stress INPUT OUTPUT"
    )]
    Arguments,
    #[error("stress inference did not provide {0}")]
    StressResponse(&'static str),
    #[error("stress inference exited with {0}")]
    StressExit(ExitStatus),
}

pub type Result<T> = std::result::Result<T, Error>;
