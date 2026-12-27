//! What looks like a key in a provider's words never reaches the log or a page.

use std::sync::LazyLock;

use regex::Regex;

const REDACTED: &str = "<redacted>";

/// Each pattern and what stays of its match. They know the form of a key (its
/// prefix, its place), never "a long string": a long hash in a message is fine.
static CREDENTIALS: LazyLock<Vec<(Regex, String)>> = LazyLock::new(|| {
    [
        // Anthropic's tokens and keys, OpenRouter's keys.
        (r"sk-(?:ant-(?:oat|ort|api)\d{2}|or-v1)-[A-Za-z0-9_-]+", REDACTED.to_string()),
        (r"(?i)(bearer\s+)\S+", format!("${{1}}{REDACTED}")),
        (
            r#"(?i)"(access_token|refresh_token|id_token|api[_-]?key|client_secret)"\s*:\s*"[^"]*""#,
            format!(r#""$1":"{REDACTED}""#),
        ),
    ]
    .into_iter()
    .filter_map(|(pattern, kept)| Some((Regex::new(pattern).ok()?, kept)))
    .collect()
});

pub(crate) fn without_credentials(text: &str) -> String {
    CREDENTIALS
        .iter()
        .fold(text.to_string(), |text, (pattern, kept)| {
            pattern.replace_all(&text, kept.as_str()).into_owned()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_credential_is_blanked_and_the_rest_stays() {
        for (line, secret, left) in [
            (
                "loaded auth: sk-ant-oat01-AABBCCDDEEFF00112233 now",
                "AABBCCDDEEFF",
                "loaded auth: <redacted> now",
            ),
            (
                "refreshing with sk-ant-ort01-ZZYYXXWWVVUUTTSS",
                "ZZYYXXWW",
                "refreshing with <redacted>",
            ),
            (
                "using key sk-ant-api03-abcdefghijklmnop",
                "abcdefgh",
                "using key <redacted>",
            ),
            (
                "invalid credentials: sk-or-v1-FAKEnotARealKey_test_XYZ",
                "sk-or-v1-",
                "invalid credentials: <redacted>",
            ),
            (
                "Authorization: Bearer eyJhbGciOiJ.OPAQUE-VALUE.sig",
                "OPAQUE-VALUE",
                "Authorization: Bearer <redacted>",
            ),
            (
                r#"{"access_token":"abc123secret","refresh_token" : "def456secret","type":"x"}"#,
                "secret",
                r#"{"access_token":"<redacted>","refresh_token":"<redacted>","type":"x"}"#,
            ),
        ] {
            let told = without_credentials(line);
            assert!(!told.contains(secret), "{told}");
            assert_eq!(told, left);
        }
    }

    #[test]
    fn a_line_without_a_credential_stays_as_it_is() {
        for line in [
            r#"[anthropic_auth.go:655] Token refresh attempt 1 failed: token refresh failed with status 400: {"error": "invalid_grant", "error_description": "Refresh token not found or invalid"}"#,
            "management asset updated successfully (hash=5eff7e63a6cafe5f32d3622877feb284a80a5ee60ede8c8790d6ab9516acb732)",
        ] {
            assert_eq!(without_credentials(line), line);
        }
    }

    #[test]
    fn every_pattern_is_in_use() {
        assert_eq!(CREDENTIALS.len(), 3);
    }
}
