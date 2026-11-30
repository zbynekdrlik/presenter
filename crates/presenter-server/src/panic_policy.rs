//! What a panic does in this server (#1011).
//!
//! RED stage: models today's release build (`panic = "abort"`): every panic
//! ends the process, wherever it happens.

use std::future::Future;

/// Install the process-wide panic hook. Called first thing in `main`.
pub fn install() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        default(info);
        std::process::abort();
    }));
}

/// Run `future` as a contained task.
pub(crate) fn contained<F: Future>(future: F) -> F {
    future
}

/// Runs one `#[test]` again in a child process, where it can install the
/// process-wide hook and be killed without touching the other tests.
#[cfg(test)]
pub(crate) mod child {
    use std::process::{Command, Output};

    const VAR: &str = "PRESENTER_PANIC_POLICY_CHILD";

    /// Whether this process is such a child.
    pub(crate) fn is_child() -> bool {
        std::env::var_os(VAR).is_some()
    }

    /// Run the test `path` (without the crate name) alone in a child.
    pub(crate) fn run(path: &str) -> Output {
        let exe = std::env::current_exe().expect("the test binary");
        Command::new(exe)
            .args([path, "--exact", "--nocapture", "--test-threads=1"])
            .env(VAR, "1")
            .output()
            .expect("the child test process")
    }

    /// The child's log goes to its stdout, where the parent reads it.
    pub(crate) fn log_to_stdout() {
        tracing_subscriber::fmt()
            .with_writer(std::io::stdout)
            .with_ansi(false)
            .init();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;

    const SIGABRT: i32 = 6;

    /// `panic = …` of the `[profile.release]` section of a cargo config.
    fn release_panic(config: &str) -> Option<String> {
        let mut in_release = false;
        for line in config.lines().map(str::trim) {
            if line.starts_with('[') {
                in_release = line == "[profile.release]";
            } else if let Some(value) = line.strip_prefix("panic") {
                if in_release {
                    let value = value.trim_start().strip_prefix('=')?.trim();
                    return Some(value.trim_matches('"').to_string());
                }
            }
        }
        None
    }

    #[test]
    fn release_builds_unwind_and_the_wasm_ui_still_aborts() {
        let read = |path: &str| {
            std::fs::read_to_string(format!("{}/../../{path}", env!("CARGO_MANIFEST_DIR")))
                .expect(path)
        };
        let server = read(".cargo/config.toml");
        assert_eq!(release_panic(&server).as_deref(), Some("unwind"));
        let ui = read("crates/presenter-ui/.cargo/config.toml");
        assert_eq!(release_panic(&ui).as_deref(), Some("abort"));
    }

    #[test]
    fn a_panic_outside_a_contained_task_still_ends_the_server() {
        if child::is_child() {
            child::log_to_stdout();
            install();
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("runtime");
            let joined =
                runtime.block_on(async { tokio::spawn(async { panic!("an NDI loop bug") }).await });
            println!("SURVIVED {}", joined.is_err());
            return;
        }
        let out = child::run(
            "panic_policy::tests::a_panic_outside_a_contained_task_still_ends_the_server",
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.signal(), Some(SIGABRT), "{stdout}\n{stderr}");
        assert!(!stdout.contains("SURVIVED"), "{stdout}");
        assert!(
            stdout.contains("presenter::panic"),
            "an ERROR line: {stdout}"
        );
        assert!(stdout.contains("an NDI loop bug"), "{stdout}");
    }

    #[test]
    fn a_panic_inside_a_contained_task_reaches_its_join_handle() {
        if child::is_child() {
            child::log_to_stdout();
            install();
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("runtime");
            let joined = runtime.block_on(async {
                tokio::spawn(contained(async { panic!("a renewal bug") })).await
            });
            let panicked = joined.is_err_and(|error| error.is_panic());
            println!("SURVIVED panicked={panicked}");
            return;
        }
        let out = child::run(
            "panic_policy::tests::a_panic_inside_a_contained_task_reaches_its_join_handle",
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{:?}\n{stdout}\n{stderr}", out.status);
        assert!(stdout.contains("SURVIVED panicked=true"), "{stdout}");
        assert!(
            stdout.contains("presenter::panic"),
            "an ERROR line: {stdout}"
        );
    }
}
