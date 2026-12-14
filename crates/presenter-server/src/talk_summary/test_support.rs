//! A fake yt-dlp for the tests (#1080): a small shell script that reads the
//! `-o` template, writes the caption files a real run would and prints the
//! video's JSON. Never a real YouTube request.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// The captions the fake writes: one line at 0:01.
pub(crate) const JSON3: &str = r#"{"events":[{"tStartMs":1000,"segs":[{"utf8":"hello"}]},{"tStartMs":61000,"segs":[{"utf8":"Proverbs 29:18"}]}]}"#;

/// `files` = the suffixes it writes (`en.json3`), `exit` its status,
/// `stderr` what it says, `sleep` seconds before answering. The id in the
/// file names is whatever the `-o` template's `%(id)s` stands for: the fake
/// takes it from the URL's `v=`.
pub(crate) fn fake_ytdlp(
    dir: &Path,
    files: &[&str],
    exit: i32,
    stderr: &str,
    sleep: u32,
) -> PathBuf {
    let path = dir.join("yt-dlp");
    let writes: String = files
        .iter()
        .map(|suffix| format!("printf '%s' '{JSON3}' > \"$out.{suffix}\"\n"))
        .collect();
    let script = format!(
        "#!/bin/sh\nset -eu\nout=''\nprev=''\nid=''\nfor arg in \"$@\"; do\n  if [ \"$prev\" = '-o' ]; then out=\"$arg\"; fi\n  case \"$arg\" in *watch?v=*) id=${{arg##*v=}} ;; esac\n  prev=$arg\ndone\nout=$(printf '%s' \"$out\" | sed \"s/%(id)s/$id/\")\nsleep {sleep}\n{writes}echo '{stderr}' >&2\necho '{{\"title\": \" A talk \", \"duration\": 8258.4}}'\nexit {exit}\n"
    );
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}
