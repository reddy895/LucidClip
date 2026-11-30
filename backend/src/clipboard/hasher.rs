//! Cryptographic Content Hashing for Deduplication

use std::collections::HashSet;

use sha2::{Digest, Sha256};

use crate::clipboard::normalize::canonical_text;

/// Computes SHA-256 hash of canonical clipboard text.
///
/// Canonicalization converts CRLF/CR to LF, removes NUL bytes, and ignores
/// trailing line endings so repeated copies deduplicate consistently.
pub fn hash_content(content: &str) -> String {
    hash_bytes(b"", canonical_text(content).as_bytes())
}

/// Hash bytes with a domain separator so distinct clipboard kinds cannot collide.
pub fn hash_bytes(domain: &[u8], bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(domain);
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

/// Trim, reject NUL-containing paths, and remove duplicates while preserving
/// the order supplied by the operating system.
pub fn canonical_file_list(files: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut unique = Vec::new();
    for file in files {
        let file = file.trim().to_string();
        if file.is_empty() || file.contains('\0') || !seen.insert(file.clone()) {
            continue;
        }
        unique.push(file);
    }
    unique
}

/// Hash a canonical file list in the same domain used by the clipboard service.
pub fn hash_files(files: &[String]) -> String {
    let content = canonical_file_list(files).join("\n");
    hash_bytes(b"lucidclip-files\0", content.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashing_is_domain_separated_and_normalizes_line_endings() {
        assert_eq!(hash_content("one\r\ntwo\r\n"), hash_content("one\ntwo"));
        assert_ne!(hash_bytes(b"files\0", b"a"), hash_bytes(b"", b"a"));
    }

    #[test]
    fn file_hashing_ignores_duplicates_whitespace_and_empty_entries() {
        let first = vec![" /tmp/a ".into(), "/tmp/b".into(), "/tmp/a".into()];
        let second = vec!["/tmp/a".into(), "/tmp/b".into()];
        assert_eq!(hash_files(&first), hash_files(&second));
        assert_ne!(hash_files(&first), hash_content("/tmp/a\n/tmp/b"));
    }

    #[test]
    fn canonical_file_list_rejects_nul_paths() {
        assert_eq!(
            canonical_file_list(&["/tmp/a".into(), "/tmp/\0bad".into()]),
            vec!["/tmp/a".to_string()]
        );
    }
}
