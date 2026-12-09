//! #850 §6.1 / #1061: the ONE media query that makes a page a phone page. The
//! WASM shell (`presenter-ui::state::phone_shell`) and the SSR home page's
//! usage script (`presenter-server::ui::home`) both read it, so the usage
//! log's `shell` means the same everywhere.

/// A narrow screen, or a touch screen in landscape too low for the desktop.
pub const PHONE_SHELL_QUERY: &str = "(max-width: 768px), (pointer: coarse) and (max-height: 500px)";
