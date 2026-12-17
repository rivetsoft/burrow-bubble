//! The server's two secrets from its environment, `BURROW_BUBBLE_SECRET_KEY` and
//! `BURROW_BUBBLE_INCUS_TOKEN`, read once at start and then taken out of the environment, so no
//! program the server starts (an engine, a tool server, Podman,
//! curl) is handed them.

use std::sync::OnceLock;

use crate::computers::INCUS_TOKEN_ENV;
use crate::integrations::KEY_ENV;

static SECRET_KEY: OnceLock<Option<String>> = OnceLock::new();
static INCUS_TOKEN: OnceLock<Option<String>> = OnceLock::new();

/// Reads both and removes them from the environment. Runs at the top of main, before any thread
/// starts.
pub fn take() {
    let _ = SECRET_KEY.set(take_var(KEY_ENV));
    let _ = INCUS_TOKEN.set(take_var(INCUS_TOKEN_ENV));
}

/// `BURROW_BUBBLE_SECRET_KEY`, as it was at start.
pub fn secret_key() -> Option<&'static str> {
    SECRET_KEY.get().and_then(Option::as_deref)
}

/// `BURROW_BUBBLE_INCUS_TOKEN`, as it was at start.
pub fn incus_token() -> Option<&'static str> {
    INCUS_TOKEN.get().and_then(Option::as_deref)
}

/// The variable's value, with it gone from the environment.
fn take_var(name: &str) -> Option<String> {
    let value = std::env::var(name).ok();
    // SAFETY: called from take, before the server starts any thread.
    unsafe { std::env::remove_var(name) };
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_read_at_start_is_gone_from_the_environment() {
        // SAFETY: names only this test uses.
        unsafe { std::env::set_var("BURROW_BUBBLE_TAKE_TEST", "sealing") };
        assert_eq!(take_var("BURROW_BUBBLE_TAKE_TEST").as_deref(), Some("sealing"));
        assert!(std::env::var_os("BURROW_BUBBLE_TAKE_TEST").is_none(), "it isn't left for a program the server starts");
        assert_eq!(take_var("BURROW_BUBBLE_TAKE_TEST"), None);
    }
}
