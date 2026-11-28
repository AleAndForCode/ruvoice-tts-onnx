use std::{
    fs,
    io::{self, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

#[path = "reference/mod.rs"]
mod reference;

const CLI: &str = env!("CARGO_BIN_EXE_ruvoice-prepare");

#[derive(Debug, thiserror::Error)]
enum TestError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Size(#[from] std::num::TryFromIntError),
    #[error("failed to create the CLI input pipe")]
    Input,
    #[error("Bash is required for the stress protocol fixture")]
    Shell,
    #[error(transparent)]
    Environment(#[from] std::env::VarError),
    #[error("invalid WAV header or sample range")]
    Wave,
}

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> io::Result<Self> {
        let directory =
            std::env::temp_dir().join(format!("ruvoice-cli-{}-{name}", std::process::id()));
        fs::create_dir(&directory)?;
        Ok(Self(directory))
    }

    fn write(&self, name: &str, contents: impl AsRef<[u8]>) -> io::Result<PathBuf> {
        let path = self.0.join(name);
        fs::write(&path, contents)?;
        Ok(path)
    }

    fn model(&self) -> Result<(), TestError> {
        fs::create_dir(self.0.join("silero"))?;
        let header = serde_json::to_vec(&serde_json::json!({
            "symbols": "_~|.!+привет ",
            "symbol_to_id": {"_":0,"~":1,"|":2,".":3,"п":4,"р":5,"и":6,"в":7,"е":8,"т":9," ":10,"+":11,"!":12},
            "sos": "|", "eos": "~", "alphabet": "привет+",
            "speakers": {"xenia": 4, "aidar": 1, "baya": 3},
            "bases": {}, "type2id": {"st":0},
            "wh_forms": ["что"], "leading_fillers": [], "tag_patterns": ["ли$"],
            "bert": {"cls":2,"sep":3,"pad":0,"unk":1,"homo_start":16,"homo_end":17}
        }))?;
        let mut binary = 0x5256_5342_u32.to_le_bytes().to_vec();
        binary.extend_from_slice(&u32::try_from(header.len())?.to_le_bytes());
        binary.extend_from_slice(&header);
        binary.resize((binary.len() + 3) & !3, 0);
        binary.extend([0; 48]);
        let _path = self.write("silero/stress.bin", binary)?;
        Ok(())
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            eprintln!("could not clean CLI fixture {}: {error}", self.0.display());
        }
    }
}

fn run(input: &[u8], assets: &Path, voice: &str, engine: &Path) -> Result<Output, TestError> {
    invoke(
        Command::new(CLI)
            .arg(assets)
            .arg(voice)
            .arg(engine)
            .args(["unused-models", "1"]),
        input,
    )
}

fn invoke(command: &mut Command, input: &[u8]) -> Result<Output, TestError> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let sent = child
        .stdin
        .take()
        .ok_or(TestError::Input)
        .and_then(|mut pipe| Ok(pipe.write_all(input)?));
    let output = child.wait_with_output()?;
    sent?;
    Ok(output)
}

#[test]
fn compiles_a_sorted_dictionary_and_preserves_last_duplicate() -> Result<(), TestError> {
    let fixture = Fixture::new("dict")?;
    let source = fixture.write(
        "stress.txt",
        "# comment\nБОР бор\nа +а\nБор б+ор\nпрочерк\n",
    )?;
    let result = fixture.0.join("stress.bin");
    let output = Command::new(CLI)
        .arg("--compile-stress")
        .arg(source)
        .arg(&result)
        .output()?;
    assert!(output.status.success(), "{output:?}");
    let binary = fs::read(result)?;
    let mut expected = b"\x07\0\0\0ruvoice\0\x02\0\0\0\0\0\0\0\x09\0\0\0\x1a\0\0\0\x02\0".to_vec();
    expected.extend("а".as_bytes());
    expected.extend(b"\x03\0");
    expected.extend("+а".as_bytes());
    expected.extend(b"\x06\0");
    expected.extend("бор".as_bytes());
    expected.extend(b"\x07\0");
    expected.extend("б+ор".as_bytes());
    assert_eq!(binary, expected);
    Ok(())
}

#[test]
fn lists_sorted_voices_from_model_header() -> Result<(), TestError> {
    let fixture = Fixture::new("voices")?;
    fixture.model()?;
    let output = Command::new(CLI)
        .arg(&fixture.0)
        .arg("--list-voices")
        .output()?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"aidar\nbaya\nxenia\n");
    Ok(())
}

#[test]
fn rejects_invalid_input_before_launching_inference() -> Result<(), TestError> {
    let fixture = Fixture::new("input")?;
    fixture.model()?;
    let invalid = [
        (
            b"   \n".as_slice(),
            "xenia",
            "provide Russian text on stdin",
        ),
        (
            b"\xff".as_slice(),
            "xenia",
            "stream did not contain valid UTF-8",
        ),
        (b"".as_slice(), "missing", "unknown voice: missing"),
    ];
    invalid.into_iter().try_for_each(|(input, voice, message)| {
        let output = run(input, &fixture.0, voice, Path::new("unused-engine"))?;
        assert!(!output.status.success(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{output:?}"
        );
        assert_eq!(output.stdout, b"");
        Ok(())
    })
}

#[test]
fn rejects_truncated_model_and_reports_output_errors() -> Result<(), TestError> {
    let fixture = Fixture::new("truncated")?;
    fs::create_dir(fixture.0.join("silero"))?;
    let _path = fixture.write("silero/stress.bin", b"BSVR\xff\xff\xff\xff")?;
    let invalid = Command::new(CLI)
        .arg(&fixture.0)
        .arg("--list-voices")
        .output()?;
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("truncated model header"));
    let source = fixture.write("stress.txt", "а +а\n")?;
    let output = Command::new(CLI)
        .arg("--compile-stress")
        .arg(source)
        .arg(&fixture.0)
        .output()?;
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("Is a directory"));
    Ok(())
}

#[test]
fn produces_the_synthesis_plan_for_replaced_text_with_ssml() -> Result<(), TestError> {
    let fixture = Fixture::new("speech")?;
    fixture.model()?;
    let _morph = fixture.write("morph.bin", [0; 12])?;
    let _replacements = fixture.write("replace-system.txt", "превед = привет")?;
    let _hard_e = fixture.write("hard_e.txt", "")?;
    let _emoji = fixture.write("emoji_ru.tsv", "")?;
    let _symbols = fixture.write("symbols_ru.tsv", "")?;
    let source = fixture.write("stress.txt", "привет пр+ивет")?;
    let compiled = Command::new(CLI)
        .arg("--compile-stress")
        .arg(source)
        .arg(fixture.0.join("silero/stress-dict.bin"))
        .output()?;
    assert!(compiled.status.success(), "{compiled:?}");

    let shell = std::env::var_os("PATH")
        .into_iter()
        .flat_map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .map(|directory| directory.join("bash"))
        .find(|path| path.is_file())
        .ok_or(TestError::Shell)?;
    let script = format!(
        "#!{}
{}",
        shell.display(),
        r#"
while IFS= read -r request; do
    case "$request" in
        '{"op":"accentor","words":["привет"]}') printf '%s\n' '[[[0.1,0.9]],[[1.0]]]' ;;
        *) exit 3 ;;
    esac
done
"#
    );
    let engine = fixture.write("engine", script)?;
    fs::set_permissions(&engine, fs::Permissions::from_mode(0o700))?;
    let text = r#"<speak><prosody rate="fast"><emphasis>Превед</emphasis></prosody><break time="500ms"/></speak>"#;
    let output = run(text.as_bytes(), &fixture.0, "xenia", &engine)?;
    assert!(output.status.success(), "{output:?}");
    let plan = output
        .stdout
        .split(|&letter| letter == b'\n')
        .filter(|line| !line.is_empty())
        .map(serde_json::from_slice::<serde_json::Value>)
        .collect::<std::result::Result<Vec<_>, _>>()?;
    assert_eq!(
        plan,
        [
            serde_json::json!({"speaker":4,"lead_in":300}),
            serde_json::json!({
                "pause":500, "seq":[2,4,5,11,6,7,8,9,3,1],
                "rates":[1.0,1.2,1.2,1.2,1.2,1.2,1.2,1.2,1.2,1.0],
                "pitches":[1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0],
                "type_ids":[0,0,0,0,0,0,0,0,0,0],
                "overrides":[-1,-1,-1,-1,-1,-1,-1,-1,1,-1],
                "focus":[0,3,3,3,3,3,3,3,3,0],
            }),
        ]
    );
    let failed = run("Иное.".as_bytes(), &fixture.0, "xenia", &engine)?;
    assert!(!failed.status.success());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("did not provide a JSON response"));
    Ok(())
}
