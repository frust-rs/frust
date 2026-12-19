//! The `manifest.txt` text format inside a staged asset directory.
//!
//! ```text
//! frust-assets 1 <stamp>
//! <size in bytes><TAB><key>
//! ```
//!
//! Line 1 is the header with a 16-hex-digit stamp; every following line is
//! one asset, sorted by key, with `\n` line endings. The run-time crate
//! parses the same format.

use std::fmt::Write as _;

/// Whether `key` is a valid asset key: non-empty, no `\\`, no control
/// character, and no empty, `.` or `..` component (so it neither starts nor
/// ends with `/`).
///
/// This is the same rule as `check_key` in the run-time `frust-assets` crate,
/// which this crate must not depend on; the two must change together.
pub fn is_valid_key(key: &str) -> bool {
    !key.is_empty()
        && !key.contains('\\')
        && !key.chars().any(char::is_control)
        && key.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

/// The header word every manifest starts with.
pub const MAGIC: &str = "frust-assets";
/// The format version this module writes and reads.
pub const VERSION: u32 = 1;

/// One asset line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestEntry {
    /// Size of the file in bytes.
    pub size: u64,
    /// Project-relative path with forward slashes.
    pub key: String,
}

/// A parsed or to-be-written manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestFile {
    /// 16 lowercase hex digits over every key, size and content.
    pub stamp: String,
    /// The assets, sorted by key.
    pub entries: Vec<ManifestEntry>,
}

/// Why a manifest text was refused.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum ManifestParseError {
    /// The first line is missing or not `frust-assets <version> <stamp>`.
    #[error("asset manifest header is not `frust-assets <version> <stamp>`")]
    BadHeader,
    /// The header names a version this reader does not know.
    #[error("unsupported asset manifest version `{0}`")]
    UnsupportedVersion(String),
    /// The stamp is not 16 lowercase hex digits.
    #[error("asset manifest stamp `{0}` is not 16 hex digits")]
    BadStamp(String),
    /// A line is not `<size><TAB><key>`.
    #[error("asset manifest line {line} is malformed")]
    MalformedLine {
        /// One-based line number.
        line: usize,
    },
}

/// A manifest entry whose key breaks the asset key rule.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
#[error("asset key `{0}` is not a valid asset key")]
pub struct InvalidKey(pub String);

impl ManifestFile {
    /// Renders the manifest text, refusing a key that fails [`is_valid_key`].
    pub fn render(&self) -> Result<String, InvalidKey> {
        if let Some(bad) = self.entries.iter().find(|e| !is_valid_key(&e.key)) {
            return Err(InvalidKey(bad.key.clone()));
        }
        let mut out = format!("{MAGIC} {VERSION} {}\n", self.stamp);
        for entry in &self.entries {
            let _ = writeln!(out, "{}\t{}", entry.size, entry.key);
        }
        Ok(out)
    }

    /// Parses manifest text.
    pub fn parse(text: &str) -> Result<Self, ManifestParseError> {
        let mut lines = text.split('\n');
        let header = lines.next().ok_or(ManifestParseError::BadHeader)?;
        let mut words = header.split(' ');
        if words.next() != Some(MAGIC) {
            return Err(ManifestParseError::BadHeader);
        }
        let version = words.next().ok_or(ManifestParseError::BadHeader)?;
        let stamp = words.next().ok_or(ManifestParseError::BadHeader)?;
        if words.next().is_some() {
            return Err(ManifestParseError::BadHeader);
        }
        if version != VERSION.to_string() {
            return Err(ManifestParseError::UnsupportedVersion(version.to_owned()));
        }
        if stamp.len() != 16
            || !stamp
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        {
            return Err(ManifestParseError::BadStamp(stamp.to_owned()));
        }
        let mut entries = Vec::new();
        let rest: Vec<&str> = lines.collect();
        for (index, line) in rest.iter().enumerate() {
            // The text ends with a newline, leaving one empty tail piece.
            if line.is_empty() && index + 1 == rest.len() {
                break;
            }
            let malformed = ManifestParseError::MalformedLine { line: index + 2 };
            let (size, key) = line.split_once('\t').ok_or(malformed.clone())?;
            if !is_valid_key(key) {
                return Err(malformed);
            }
            let size = size.parse::<u64>().map_err(|_| malformed)?;
            entries.push(ManifestEntry {
                size,
                key: key.to_owned(),
            });
        }
        Ok(Self {
            stamp: stamp.to_owned(),
            entries,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> ManifestFile {
        ManifestFile {
            stamp: "0123456789abcdef".into(),
            entries: vec![
                ManifestEntry {
                    size: 0,
                    key: "a.txt".into(),
                },
                ManifestEntry {
                    size: 42,
                    key: "dir/b c.png".into(),
                },
            ],
        }
    }

    #[test]
    fn round_trips() {
        let text = sample().render().unwrap();
        assert_eq!(
            text,
            "frust-assets 1 0123456789abcdef\n0\ta.txt\n42\tdir/b c.png\n"
        );
        assert_eq!(ManifestFile::parse(&text).unwrap(), sample());
    }

    #[test]
    fn an_empty_manifest_round_trips() {
        let empty = ManifestFile {
            stamp: "0000000000000000".into(),
            entries: vec![],
        };
        assert_eq!(
            ManifestFile::parse(&empty.render().unwrap()).unwrap(),
            empty
        );
    }

    #[test]
    fn rejects_a_wrong_header() {
        for text in [
            "",
            "other 1 0123456789abcdef\n",
            "frust-assets\n",
            "frust-assets 1\n",
        ] {
            assert_eq!(
                ManifestFile::parse(text),
                Err(ManifestParseError::BadHeader)
            );
        }
        assert!(matches!(
            ManifestFile::parse("frust-assets 1 xyz\n"),
            Err(ManifestParseError::BadStamp(_))
        ));
    }

    #[test]
    fn rejects_an_unsupported_version() {
        assert_eq!(
            ManifestFile::parse("frust-assets 2 0123456789abcdef\n"),
            Err(ManifestParseError::UnsupportedVersion("2".into()))
        );
    }

    #[test]
    fn rejects_a_malformed_line() {
        for tail in [
            "no-tab\n",
            "x\ta.txt\n",
            "5\t\n",
            "-1\ta\n",
            "1\t/a\n",
            "1\ta/../b\n",
            "1\t./a\n",
            "1\ta//b\n",
            "1\ta/\n",
            "1\ta\\b\n",
        ] {
            let text = format!("frust-assets 1 0123456789abcdef\n{tail}");
            assert_eq!(
                ManifestFile::parse(&text),
                Err(ManifestParseError::MalformedLine { line: 2 }),
                "{tail:?}"
            );
        }
    }

    #[test]
    fn render_refuses_an_invalid_key() {
        for key in ["", "/a", "a/../b", "a/./b", "a\\b", "a\u{7}b", "a/"] {
            let manifest = ManifestFile {
                stamp: "0123456789abcdef".into(),
                entries: vec![ManifestEntry {
                    size: 1,
                    key: key.into(),
                }],
            };
            assert_eq!(manifest.render(), Err(InvalidKey(key.into())), "{key:?}");
        }
    }
}
