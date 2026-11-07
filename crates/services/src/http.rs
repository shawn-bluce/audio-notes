//! Shared HTTP plumbing for the API clients.

use std::time::Duration;

use serde::Deserialize as _;

/// Time allowed to establish a connection (DNS + TCP + TLS). The per-call
/// totals are set by each client.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

/// An agent that hands back every HTTP status as a response (the clients
/// classify statuses themselves) and never waits forever to connect.
pub(crate) fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .build()
        .new_agent()
}

/// Joins a base URL and an absolute path, tolerating a trailing slash on
/// the base.
pub(crate) fn join(base: &str, path: &str) -> String {
    format!("{}{}", base.trim_end_matches('/'), path)
}

/// Cuts `s` to at most `max` bytes on a char boundary, for error messages
/// built from arbitrary response bodies.
pub(crate) fn truncate(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// serde helper: a JSON `null` deserializes as the type's default, like a
/// missing field does under `#[serde(default)]`. Lenient parsing of API
/// answers, as Go's encoding/json is.
pub(crate) fn nullable<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn join_and_truncate() {
        assert_eq!(join("http://x/", "/a"), "http://x/a");
        assert_eq!(join("http://x", "/a"), "http://x/a");
        assert_eq!(truncate("你好", 4), "你");
        assert_eq!(truncate("abc", 10), "abc");
    }
}
