use std::fmt::Write;

use sha2::{Digest, Sha256};

/// As `sha256sum` writes it: 64 letters, small.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hex = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        // A String takes every letter.
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `printf '' | sha256sum`
    #[test]
    fn it_is_what_the_program_of_that_name_writes() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }
}
