//! The committed files the recordings are compared with.

use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;

/// Set to write the recordings anew instead of comparing with them.
const RECORD: &str = "PRESENTER_RECORD";
/// How long a slow machine may take for the answer to one request.
const ANSWER: Duration = Duration::from_secs(30);

/// An answer that never comes must fail with the name of the command.
pub(super) fn client() -> reqwest::Client {
    reqwest::Client::builder().timeout(ANSWER).build().unwrap()
}

/// What the file says, unless it is to be written anew.
pub(super) fn recorded(file: &str) -> Option<String> {
    if std::env::var_os(RECORD).is_some() {
        return None;
    }
    std::fs::read_to_string(path_of(file)).ok()
}

/// What the file says, for a recording that has its commands in the file.
pub(super) fn commands(file: &str) -> String {
    std::fs::read_to_string(path_of(file)).unwrap()
}

/// A value as people read it: on one line what fits there, and of a long list
/// its beginning and how many more there are.
pub(super) fn of(value: &Value) -> String {
    const LINE: usize = 100;
    const LONG: usize = 8;
    const SHOWN: usize = 3;
    let line = value.to_string();
    let (brackets, parts) = match value {
        _ if line.chars().count() <= LINE => return line,
        Value::Object(fields) => {
            let field = |(key, value): (&String, &Value)| format!("{key:?}: {}", of(value));
            (["{", "}"], fields.iter().map(field).collect())
        }
        Value::Array(items) => {
            let shown = if items.len() > LONG {
                SHOWN
            } else {
                items.len()
            };
            let mut parts: Vec<String> = items[..shown].iter().map(of).collect();
            if shown < items.len() {
                parts.push(format!("… {} more", items.len() - shown));
            }
            (["[", "]"], parts)
        }
        _ => return line,
    };
    let inside = parts.join(",\n").replace('\n', "\n  ");
    format!("{}\n  {inside}\n{}", brackets[0], brackets[1])
}

/// Compare with the file, or write it when asked to. What is not as recorded is
/// kept in `target/recordings/`, which a failed job in CI uploads.
pub(super) fn finish(file: &str, text: &str) {
    if std::env::var_os(RECORD).is_some() {
        std::fs::write(path_of(file), text).unwrap();
        return;
    }
    let expected = recorded(file).unwrap_or_default();
    if expected != text {
        let now = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/recordings")
            .join(format!("{file}.txt"));
        std::fs::create_dir_all(now.parent().unwrap()).unwrap();
        std::fs::write(now, text).unwrap();
        panic!("{}", difference(file, &expected, text));
    }
}

fn path_of(file: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("src/recordings")
        .join(format!("{file}.txt"))
}

/// The first entry that is not as recorded.
fn difference(file: &str, expected: &str, actual: &str) -> String {
    let steps =
        |text: &str| -> Vec<String> { text.split("\n\n").map(ToString::to_string).collect() };
    let (expected, actual) = (steps(expected), steps(actual));
    let at = (0..expected.len().max(actual.len()))
        .find(|&at| expected.get(at) != actual.get(at))
        .unwrap_or_default();
    let nothing = "(nothing)".to_string();
    format!(
        "recordings/{file}.txt: this is not as recorded.\n\n--- recorded\n{}\n\n--- now\n{}\n\n\
         If the change is wanted, record it with {RECORD}=1, or take the file from the \
         artifact \"recordings\" of the failed run, and read its diff.",
        expected.get(at).unwrap_or(&nothing),
        actual.get(at).unwrap_or(&nothing),
    )
}
