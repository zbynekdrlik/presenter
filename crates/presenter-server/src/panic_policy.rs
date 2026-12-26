//! What a panic does in this server (#1011).
//!
//! Release builds unwind (`.cargo/config.toml`), but only so that a panic in
//! a CONTAINED task can be caught: [`install`]'s hook logs every panic as an
//! ERROR, then
//! - inside [`contained`] (today: the supervised HTTPS listener,
//!   `https::supervise`) lets it unwind into that task's `JoinHandle`, whose
//!   supervisor shows it on `/healthz` and starts the task again;
//! - on the thread [`CERTIFICATE_THREAD`] lets it unwind too: `wstack-https`
//!   catches it there and says so on `/healthz` (#1138);
//! - anywhere else ends the process with `abort`, as `panic = "abort"` did:
//!   systemd starts the server again. No other task can die silently.
//!
//! A task opts in only when its supervisor really notices its death and
//! nothing it shares can be left half-changed by the unwind.
//!
//! The hook logs through `tracing` before it aborts: a tracing layer must
//! tolerate being entered again from the hook (a panic inside a layer that
//! holds a non-reentrant lock would hang instead of ending the server).

use std::future::Future;
use std::panic::PanicHookInfo;

const LOG_TARGET: &str = "presenter::panic";

/// The name `wstack_https::keep` gives its thread.
const CERTIFICATE_THREAD: &str = "https";

tokio::task_local! {
    /// Set while a contained task is polled.
    static CONTAINED: ();
}

/// Install the process-wide panic hook. Called in `main` right after tracing
/// is set up.
pub fn install() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let place = info
            .location()
            .map_or_else(|| "-".to_string(), ToString::to_string);
        let thread = std::thread::current();
        let thread = thread.name().unwrap_or("-");
        if is_contained() {
            // The text may hold a secret: the supervisor logs it redacted.
            tracing::error!(
                target: LOG_TARGET, %place, thread,
                "a contained panic: only its task stops, and whoever runs it goes on"
            );
            return;
        }
        tracing::error!(
            target: LOG_TARGET, %place, thread, text = panic_text(info),
            "a panic: the server ends here and systemd starts it again"
        );
        default(info);
        std::process::abort();
    }));
}

/// Run `future` so that a panic inside it stays in its task (see the module
/// doc). A task it spawns is NOT contained.
pub(crate) fn contained<F: Future>(future: F) -> impl Future<Output = F::Output> {
    CONTAINED.scope((), future)
}

fn is_contained() -> bool {
    CONTAINED.try_with(|()| ()).is_ok() || std::thread::current().name() == Some(CERTIFICATE_THREAD)
}

fn panic_text<'a>(info: &'a PanicHookInfo<'_>) -> &'a str {
    let payload = info.payload();
    let text = payload.downcast_ref::<String>().map(String::as_str);
    text.or_else(|| payload.downcast_ref::<&str>().copied())
        .unwrap_or("no text")
}

/// Runs one `#[test]` again in a child process, where it can install the
/// process-wide hook and be killed without touching the other tests.
#[cfg(test)]
pub(crate) mod child {
    use std::process::{Command, Output};

    const VAR: &str = "PRESENTER_PANIC_POLICY_CHILD";

    /// Whether this process is the child running the test `path` (a stray
    /// variable never turns a whole test run into a child).
    pub(crate) fn is_child(path: &str) -> bool {
        std::env::var(VAR).is_ok_and(|value| value == path)
    }

    /// Run the test `path` (without the crate name) alone in a child.
    pub(crate) fn run(path: &str) -> Output {
        let exe = std::env::current_exe().expect("the test binary");
        Command::new(exe)
            .args([path, "--exact", "--nocapture", "--test-threads=1"])
            .env(VAR, path)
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

    /// Wait the way a real task does before it panics (after
    /// network awaits, maybe on another worker thread).
    pub(crate) async fn after_awaits() {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        tokio::task::yield_now().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;

    const SIGABRT: i32 = 6;
    const OUTSIDE: &str =
        "panic_policy::tests::a_panic_outside_a_contained_task_still_ends_the_server";
    const INSIDE: &str =
        "panic_policy::tests::a_panic_inside_a_contained_task_reaches_its_join_handle";
    const KEEPER: &str =
        "panic_policy::tests::a_panic_on_the_certificate_thread_does_not_end_the_server";
    const NESTED: &str = "panic_policy::tests::a_task_spawned_by_a_contained_task_is_not_contained";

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

    // Multi-thread runtimes like the server's: a task can move between the
    // worker threads across its awaits.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_panic_outside_a_contained_task_still_ends_the_server() {
        if child::is_child(OUTSIDE) {
            child::log_to_stdout();
            install();
            let joined = tokio::spawn(async {
                child::after_awaits().await;
                panic!("an NDI loop bug")
            })
            .await;
            println!("SURVIVED {}", joined.is_err());
            return;
        }
        let out = child::run(OUTSIDE);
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

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_panic_inside_a_contained_task_reaches_its_join_handle() {
        if child::is_child(INSIDE) {
            child::log_to_stdout();
            install();
            let joined = tokio::spawn(contained(async {
                child::after_awaits().await;
                panic!("a renewal bug")
            }))
            .await;
            let panicked = joined.is_err_and(|error| error.is_panic());
            println!("SURVIVED panicked={panicked}");
            return;
        }
        let out = child::run(INSIDE);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{:?}\n{stdout}\n{stderr}", out.status);
        assert!(stdout.contains("SURVIVED panicked=true"), "{stdout}");
        assert!(
            stdout.contains("presenter::panic"),
            "an ERROR line: {stdout}"
        );
    }

    /// `wstack_https::keep` catches its own panics on a thread of its own; the
    /// name is read from the real part, so a new version cannot change it.
    #[tokio::test]
    async fn a_panic_on_the_certificate_thread_does_not_end_the_server() {
        if child::is_child(KEEPER) {
            child::log_to_stdout();
            install();
            let dir = tempfile::tempdir().expect("dir");
            let store = wstack_https::Store::new(dir.path());
            let (tell, mut told) = tokio::sync::mpsc::unbounded_channel();
            let kept = wstack_https::keep(
                "app.example.org".into(),
                "presenter",
                "nobody can be asked".into(),
                store,
                move |https| {
                    if https.error.is_some() {
                        let _ = tell.send(());
                        panic!("a bug on the certificate thread");
                    }
                },
            );
            told.recv().await;
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            drop(kept);
            println!("SURVIVED");
            return;
        }
        let out = child::run(KEEPER);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "{:?}\n{stdout}", out.status);
        assert!(stdout.contains("SURVIVED"), "{stdout}");
        assert!(stdout.contains("a contained panic"), "{stdout}");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_task_spawned_by_a_contained_task_is_not_contained() {
        if child::is_child(NESTED) {
            child::log_to_stdout();
            install();
            let joined = tokio::spawn(contained(async {
                child::after_awaits().await;
                tokio::spawn(async { panic!("a bug in a spawned helper") }).await
            }))
            .await;
            println!("SURVIVED {}", joined.is_err());
            return;
        }
        let out = child::run(NESTED);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.signal(), Some(SIGABRT), "{stdout}\n{stderr}");
        assert!(!stdout.contains("SURVIVED"), "{stdout}");
        assert!(stdout.contains("a bug in a spawned helper"), "{stdout}");
    }
}
