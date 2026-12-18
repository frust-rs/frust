//! The `manifest.txt` parser: a `frust-assets 1 <stamp>` header, then `<size><TAB><key>` lines.

use crate::AssetError;

/// The first word of the header line.
const MAGIC: &str = "frust-assets";
/// The only format version this crate reads.
const VERSION: u32 = 1;

/// One bundled asset as the manifest lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) key: String,
    pub(crate) size: u64,
}

/// A parsed manifest: the build stamp and every entry, sorted by key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Manifest {
    stamp: String,
    entries: Vec<Entry>,
}

fn malformed(reason: impl Into<String>) -> AssetError {
    AssetError::Manifest {
        reason: reason.into(),
    }
}

impl Manifest {
    /// Parses the manifest text, rejecting a wrong header, an unsupported version, a malformed
    /// line, an invalid key and a duplicate key.
    pub(crate) fn parse(text: &str) -> Result<Self, AssetError> {
        let body = text.strip_suffix('\n').unwrap_or(text);
        let mut lines = body.split('\n');
        let header = lines.next().unwrap_or_default();
        let mut words = header.splitn(3, ' ');
        if words.next() != Some(MAGIC) {
            return Err(malformed(format!(
                "header {header:?} is not `{MAGIC} <version> <stamp>`"
            )));
        }
        let version = words.next().unwrap_or_default();
        if version != VERSION.to_string() {
            return Err(malformed(format!(
                "unsupported version {version:?} (this build reads version {VERSION})"
            )));
        }
        let stamp = words.next().unwrap_or_default();
        if stamp.is_empty() || stamp.chars().any(char::is_control) {
            return Err(malformed(format!("header {header:?} has no valid stamp")));
        }
        let mut entries = Vec::new();
        for (index, line) in lines.enumerate() {
            let number = index + 2;
            let (size, key) = line
                .split_once('\t')
                .ok_or_else(|| malformed(format!("line {number}: expected `<size><TAB><key>`")))?;
            if size.is_empty() || !size.bytes().all(|b| b.is_ascii_digit()) {
                return Err(malformed(format!(
                    "line {number}: size {size:?} is not a number"
                )));
            }
            let size = size
                .parse::<u64>()
                .map_err(|_| malformed(format!("line {number}: size {size:?} is out of range")))?;
            crate::check_key(key)
                .map_err(|_| malformed(format!("line {number}: invalid key {key:?}")))?;
            entries.push(Entry {
                key: key.to_owned(),
                size,
            });
        }
        entries.sort_by(|a, b| a.key.cmp(&b.key));
        if let Some(pair) = entries.windows(2).find(|pair| pair[0].key == pair[1].key) {
            return Err(malformed(format!("key {:?} is listed twice", pair[0].key)));
        }
        Ok(Self {
            stamp: stamp.to_owned(),
            entries,
        })
    }

    /// The build stamp from the header.
    pub(crate) fn stamp(&self) -> &str {
        &self.stamp
    }

    /// Every key, sorted.
    pub(crate) fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|entry| entry.key.as_str())
    }

    /// The entry for `key`, if the manifest lists it.
    pub(crate) fn entry(&self, key: &str) -> Option<&Entry> {
        self.entries
            .binary_search_by(|entry| entry.key.as_str().cmp(key))
            .ok()
            .map(|index| &self.entries[index])
    }

    /// Whether any key lies under `prefix` (a key's leading components); `""` is every key.
    pub(crate) fn has_under(&self, prefix: &str) -> bool {
        if prefix.is_empty() {
            return !self.entries.is_empty();
        }
        self.keys().any(|key| {
            key.strip_prefix(prefix)
                .is_some_and(|rest| rest.starts_with('/'))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reason(text: &str) -> String {
        match Manifest::parse(text) {
            Err(AssetError::Manifest { reason }) => reason,
            other => panic!("{text:?} parsed as {other:?}"),
        }
    }

    #[test]
    fn a_well_formed_manifest_parses() {
        let text = "frust-assets 1 20261219T101500Z-abc\n3\ta.txt\n10\timg/b.png\n0\timg/c d.bin\n";
        let manifest = Manifest::parse(text).unwrap();
        assert_eq!(manifest.stamp(), "20261219T101500Z-abc");
        assert_eq!(
            manifest.keys().collect::<Vec<_>>(),
            ["a.txt", "img/b.png", "img/c d.bin"]
        );
        assert_eq!(manifest.entry("img/b.png").map(|e| e.size), Some(10));
        assert_eq!(manifest.entry("img"), None);
    }

    #[test]
    fn an_empty_bundle_and_a_missing_final_newline_parse() {
        let manifest = Manifest::parse("frust-assets 1 s\n").unwrap();
        assert_eq!(manifest.keys().count(), 0);
        assert!(!manifest.has_under(""));
        let manifest = Manifest::parse("frust-assets 1 s\n4\tk").unwrap();
        assert_eq!(manifest.keys().collect::<Vec<_>>(), ["k"]);
    }

    #[test]
    fn entries_are_sorted_by_key() {
        let manifest = Manifest::parse("frust-assets 1 s\n1\tb\n1\ta\n").unwrap();
        assert_eq!(manifest.keys().collect::<Vec<_>>(), ["a", "b"]);
    }

    #[test]
    fn prefixes_match_whole_components() {
        let manifest = Manifest::parse("frust-assets 1 s\n1\timg/a\n1\timgx\n1\tx/y/z\n").unwrap();
        assert!(manifest.has_under("img"));
        assert!(manifest.has_under("x"));
        assert!(manifest.has_under("x/y"));
        assert!(manifest.has_under(""));
        assert!(!manifest.has_under("imgx"), "a key is not a directory");
        assert!(!manifest.has_under("im"));
        assert!(!manifest.has_under("x/y/z"));
    }

    #[test]
    fn a_wrong_header_is_rejected() {
        for text in [
            "",
            "\n",
            "frust-asset 1 s\n",
            "FRUST-ASSETS 1 s\n",
            "1\ta\n",
        ] {
            assert!(reason(text).contains("header"), "{text:?}");
        }
    }

    #[test]
    fn an_unsupported_version_is_rejected() {
        for text in [
            "frust-assets 2 s\n",
            "frust-assets 0 s\n",
            "frust-assets x s\n",
            "frust-assets",
        ] {
            assert!(reason(text).contains("version"), "{text:?}");
        }
    }

    #[test]
    fn a_missing_stamp_is_rejected() {
        for text in [
            "frust-assets 1\n",
            "frust-assets 1 \n",
            "frust-assets 1 s\r\n",
        ] {
            assert!(reason(text).contains("stamp"), "{text:?}");
        }
    }

    #[test]
    fn malformed_lines_are_rejected() {
        for line in [
            "",
            "12",
            "a\tb",
            "-1\tk",
            "+1\tk",
            " 1\tk",
            "1 \tk",
            "99999999999999999999\tk",
        ] {
            let text = format!("frust-assets 1 s\n1\tok\n{line}\n");
            assert!(reason(&text).starts_with("line 3:"), "{line:?}");
        }
    }

    #[test]
    fn invalid_and_duplicate_keys_are_rejected() {
        for key in ["", "/a", "a\\b", "a//b", "../a", "a/./b", "a\rb"] {
            let text = format!("frust-assets 1 s\n1\t{key}\n");
            assert!(reason(&text).contains("invalid key"), "{key:?}");
        }
        assert!(reason("frust-assets 1 s\n1\ta\n2\ta\n").contains("listed twice"));
    }
}
