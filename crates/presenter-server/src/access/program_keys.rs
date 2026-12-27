//! The programs that may read what people said (#1163), each with a key of its
//! own in `Authorization: Bearer`. The site's settings hold only the SHA-256 of
//! a key, so a new reader gives us nothing secret: it makes a random key of 32
//! bytes, keeps it, and tells its hash.

use axum::http::{header::AUTHORIZATION, HeaderMap};
use presenter_kit::Env;
use sha2::{Digest, Sha256};

/// `content-creator:<sha256 as hex>`, more of them split by commas.
const READERS_ENV: &str = "PRESENTER_TRANSCRIPT_READERS";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ProgramKeys(Vec<Program>);

#[derive(Debug, Clone, PartialEq, Eq)]
struct Program {
    name: String,
    key_sha256: String,
}

impl ProgramKeys {
    pub(crate) fn read(env: &Env) -> Self {
        let text = env.text(READERS_ENV).unwrap_or_default();
        let entries = text.split(',').map(str::trim).filter(|one| !one.is_empty());
        let mut programs = Vec::new();
        for (n, entry) in entries.enumerate() {
            match program(entry) {
                Some(program) => programs.push(program),
                // Not what stands there: it may be the key itself.
                None => tracing::warn!(
                    entry = n + 1,
                    length = entry.len(),
                    "{READERS_ENV}: an entry is not `name:sha256` and lets nobody in"
                ),
            }
        }
        Self(programs)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The program whose key came with the request. The hashes are no secret,
    /// so how long a comparison takes tells nothing.
    pub(crate) fn who(&self, headers: &HeaderMap) -> Option<&str> {
        let sent = headers.get(AUTHORIZATION)?.to_str().ok()?;
        let (scheme, key) = sent.split_once(' ')?;
        if !scheme.eq_ignore_ascii_case("bearer") {
            return None;
        }
        let hash = hex(&Sha256::digest(key.trim()));
        let program = self.0.iter().find(|program| program.key_sha256 == hash);
        program.map(|program| program.name.as_str())
    }
}

fn program(entry: &str) -> Option<Program> {
    let (name, hash) = entry.split_once(':')?;
    let (name, hash) = (name.trim(), hash.trim().to_ascii_lowercase());
    let is_hash = hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit());
    (!name.is_empty() && is_hash).then(|| Program {
        name: name.to_string(),
        key_sha256: hash,
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `printf %s one | sha256sum`
    const ONE: &str = "7692c3ad3540bb803c020b3aee66cd8887123234ea0c6e7143c0add73ff431ed";

    fn read(readers: &str) -> ProgramKeys {
        ProgramKeys::read(&Env::of(&[(READERS_ENV, readers)]))
    }

    fn sent(authorization: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(AUTHORIZATION, authorization.parse().unwrap());
        headers
    }

    #[test]
    fn a_program_is_known_by_its_own_key_only() {
        let two = hex(&Sha256::digest("two"));
        let keys = read(&format!("clips:{ONE}, notes:{two}"));
        assert_eq!(keys.who(&sent("Bearer one")), Some("clips"));
        assert_eq!(keys.who(&sent("bearer two")), Some("notes"));
        for wrong in [
            "Bearer three",
            "Bearer ",
            "Basic one",
            "one",
            "Bearer one two",
        ] {
            assert_eq!(keys.who(&sent(wrong)), None, "{wrong}");
        }
        assert_eq!(keys.who(&sent(&format!("Bearer {ONE}"))), None);
        assert_eq!(keys.who(&HeaderMap::new()), None);
    }

    #[test]
    fn an_entry_that_is_no_hash_lets_nobody_in() {
        assert!(read("").is_empty());
        for wrong in ["clips", "clips:", "clips:abc", ":", "clips:the key itself"] {
            assert!(read(wrong).is_empty(), "{wrong}");
        }
        let keys = read(&format!("wrong:abc,clips:{ONE}"));
        assert_eq!(keys.0.len(), 1);
        assert_eq!(keys.0[0].name, "clips");
    }

    /// Somebody sets the key itself instead of its hash.
    #[test]
    fn a_key_set_by_mistake_is_not_in_the_log() {
        let capture = presenter_kit::capture::Capture::install();
        let key = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0";
        assert!(read(&format!("clips:{ONE}x,{key},{key}:clips")).is_empty());
        let warned = capture.events_with_message("lets nobody in");
        let entries: Vec<_> = warned
            .iter()
            .filter_map(|line| line.field("entry"))
            .collect();
        assert_eq!(entries, ["1", "2", "3"], "which one it was: {warned:?}");
        assert!(!format!("{warned:?}").contains(key), "{warned:?}");
    }
}
