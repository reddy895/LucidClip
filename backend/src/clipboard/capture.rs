use crate::clipboard::hasher::{canonical_file_list, hash_content, hash_files};
use crate::clipboard::media::hash_image;
use crate::platform::ClipboardSnapshot;

pub const MAX_CAPTURE_CHARS: usize = 1_000_000;
pub const MAX_CAPTURE_FILES: usize = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureLimit {
    TextChars,
    FileChars,
    FileCount,
}

impl CaptureLimit {
    pub fn describe(self) -> String {
        match self {
            Self::TextChars => {
                format!("clipboard content larger than {MAX_CAPTURE_CHARS} characters")
            }
            Self::FileChars => {
                format!("file list larger than {MAX_CAPTURE_CHARS} characters")
            }
            Self::FileCount => {
                format!("file list with more than {MAX_CAPTURE_FILES} entries")
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureKind {
    Text,
    Image,
    Files,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureFingerprint {
    pub kind: CaptureKind,
    pub hash: String,
}

pub fn fingerprint(snapshot: &ClipboardSnapshot) -> Option<CaptureFingerprint> {
    match snapshot {
        ClipboardSnapshot::Text(text) if !text.is_empty() => Some(CaptureFingerprint {
            kind: CaptureKind::Text,
            hash: hash_content(text),
        }),
        ClipboardSnapshot::Image(image)
            if image.width > 0 && image.height > 0 && !image.rgba.is_empty() =>
        {
            Some(CaptureFingerprint {
                kind: CaptureKind::Image,
                hash: hash_image(image),
            })
        }
        ClipboardSnapshot::Files(files) if !canonical_file_list(files).is_empty() => {
            Some(CaptureFingerprint {
                kind: CaptureKind::Files,
                hash: hash_files(files),
            })
        }
        _ => None,
    }
}

pub fn limit_violation(snapshot: &ClipboardSnapshot) -> Option<CaptureLimit> {
    match snapshot {
        ClipboardSnapshot::Text(text) if text.chars().count() > MAX_CAPTURE_CHARS => {
            Some(CaptureLimit::TextChars)
        }
        ClipboardSnapshot::Files(files) if files.len() > MAX_CAPTURE_FILES => {
            Some(CaptureLimit::FileCount)
        }
        ClipboardSnapshot::Files(files)
            if files.iter().map(String::len).sum::<usize>() > MAX_CAPTURE_CHARS =>
        {
            Some(CaptureLimit::FileChars)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::CapturedImage;

    fn image(red: u8) -> CapturedImage {
        CapturedImage {
            rgba: vec![
                red, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
            ],
            width: 2,
            height: 2,
        }
    }

    #[test]
    fn text_fingerprint_matches_persisted_hash() {
        let snapshot = ClipboardSnapshot::Text("one\r\ntwo\r\n".into());
        let fingerprint = fingerprint(&snapshot).unwrap();

        assert_eq!(fingerprint.kind, CaptureKind::Text);
        assert_eq!(fingerprint.hash, hash_content("one\ntwo"));
    }

    #[test]
    fn image_and_file_fingerprints_use_domain_separated_hashes() {
        let image = image(255);
        let image_fingerprint = fingerprint(&ClipboardSnapshot::Image(image.clone())).unwrap();
        assert_eq!(image_fingerprint.kind, CaptureKind::Image);
        assert_eq!(image_fingerprint.hash, hash_image(&image));

        let files = vec![" /tmp/a ".into(), "/tmp/b".into(), "/tmp/a".into()];
        let file_fingerprint = fingerprint(&ClipboardSnapshot::Files(files.clone())).unwrap();
        assert_eq!(file_fingerprint.kind, CaptureKind::Files);
        assert_eq!(file_fingerprint.hash, hash_files(&files));
    }

    #[test]
    fn empty_snapshots_have_no_fingerprint() {
        assert!(fingerprint(&ClipboardSnapshot::Text(String::new())).is_none());
        assert!(fingerprint(&ClipboardSnapshot::Files(vec![String::new()])).is_none());
        assert!(fingerprint(&ClipboardSnapshot::Image(CapturedImage {
            rgba: Vec::new(),
            width: 0,
            height: 0,
        }))
        .is_none());
    }

    #[test]
    fn oversized_text_and_file_lists_are_rejected() {
        let oversized = "x".repeat(MAX_CAPTURE_CHARS + 1);
        assert_eq!(
            limit_violation(&ClipboardSnapshot::Text(oversized)),
            Some(CaptureLimit::TextChars)
        );
        assert_eq!(
            limit_violation(&ClipboardSnapshot::Files(vec![
                "x".repeat(MAX_CAPTURE_CHARS + 1)
            ])),
            Some(CaptureLimit::FileChars)
        );
        assert_eq!(
            limit_violation(&ClipboardSnapshot::Files(vec![
                "path".into();
                MAX_CAPTURE_FILES + 1
            ])),
            Some(CaptureLimit::FileCount)
        );
        assert_eq!(
            limit_violation(&ClipboardSnapshot::Text("small".into())),
            None
        );
    }

    #[test]
    fn capture_limit_descriptions_name_the_actual_limit() {
        assert!(CaptureLimit::TextChars
            .describe()
            .contains(&MAX_CAPTURE_CHARS.to_string()));
        assert!(CaptureLimit::FileCount
            .describe()
            .contains(&MAX_CAPTURE_FILES.to_string()));
    }
}
