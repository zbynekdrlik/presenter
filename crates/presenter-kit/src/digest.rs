use std::fmt::Write;

use sha2::{Digest, Sha256};

/// As `sha256sum` writes it: 64 letters, small.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut all = Sha256InPieces::default();
    all.take(bytes);
    all.hex()
}

/// [`sha256_hex`] of what comes in pieces.
#[derive(Clone, Default)]
pub struct Sha256InPieces(Sha256);

impl Sha256InPieces {
    pub fn take(&mut self, piece: &[u8]) {
        self.0.update(piece);
    }

    /// Of all that came until now.
    #[must_use]
    pub fn hex(&self) -> String {
        let mut hex = String::with_capacity(64);
        for byte in self.0.clone().finalize() {
            // A String takes every letter.
            let _ = write!(hex, "{byte:02x}");
        }
        hex
    }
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

    #[test]
    fn pieces_make_the_same_as_the_whole() {
        let mut pieces = Sha256InPieces::default();
        for piece in [b"one".as_slice(), b"", b"two"] {
            pieces.take(piece);
        }
        assert_eq!(pieces.hex(), sha256_hex(b"onetwo"));
    }
}
