//! A fake yt-dlp for the tests (#1080): a small shell script that reads the
//! `-o` template, writes the caption files a real run would and prints the
//! video's JSON; a run without `--skip-download` (the audio path) writes
//! [`AUDIO`] to the template's file instead. Never a real YouTube request.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// The captions the fake writes: one line at 0:01.
pub(crate) const JSON3: &str = r#"{"events":[{"tStartMs":1000,"segs":[{"utf8":"hello"}]},{"tStartMs":61000,"segs":[{"utf8":"Proverbs 29:18"}]}]}"#;

/// What the fake's audio download writes (`<id>.webm`).
pub(crate) const AUDIO: &str = "FAKE-AUDIO";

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
    fake_ytdlp_lasting(dir, files, exit, stderr, sleep, 8258.4)
}

/// [`fake_ytdlp`] for a video of `duration` seconds.
pub(crate) fn fake_ytdlp_lasting(
    dir: &Path,
    files: &[&str],
    exit: i32,
    stderr: &str,
    sleep: u32,
    duration: f64,
) -> PathBuf {
    let path = dir.join("yt-dlp");
    let writes: String = files
        .iter()
        .map(|suffix| format!("printf '%s' '{JSON3}' > \"$out.{suffix}\"\n"))
        .collect();
    let script = format!(
        "#!/bin/sh\nset -eu\nout=''\nprev=''\nid=''\nskip=0\nfor arg in \"$@\"; do\n  if [ \"$prev\" = '-o' ]; then out=\"$arg\"; fi\n  case \"$arg\" in *watch?v=*) id=${{arg##*v=}} ;; --skip-download) skip=1 ;; esac\n  prev=$arg\ndone\nout=$(printf '%s' \"$out\" | sed \"s/%(id)s/$id/; s/%(ext)s/webm/\")\nsleep {sleep}\nif [ $skip = 1 ]; then\n  :\n{writes}else\n  printf '%s' '{AUDIO}' > \"$out\"\nfi\necho '{stderr}' >&2\necho '{{\"title\": \" A talk \", \"duration\": {duration}}}'\nexit {exit}\n"
    );
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}
