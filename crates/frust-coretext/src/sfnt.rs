//! The `sfnt` table reads the face checks and the variation instances rest on:
//! the table directory of a font file or collection, a table's record and
//! extent, `head.unitsPerEm`, and big-endian integers. Every read is bounds
//! checked: the bytes come from a font.
//!
//! `frust-engine` keeps its own copy of the directory and `head` reads
//! (`text/mod.rs`) on purpose: the two must accept the same bytes.

/// The OpenType table directory's own fixed header length.
const TABLE_DIRECTORY_LEN: usize = 12;
/// One table record: tag, checksum, offset, length.
const TABLE_RECORD_LEN: usize = 16;
/// The `head` table's fixed length.
const HEAD_TABLE_LEN: usize = 54;
/// Byte offset of `unitsPerEm` inside the `head` table.
const HEAD_UNITS_PER_EM: usize = 18;
/// `head`, as a table record's tag reads.
const HEAD_TAG: [u8; 4] = *b"head";
/// A font collection's own file tag.
const TTC_TAG: [u8; 4] = *b"ttcf";
/// Byte offset of a collection header's major version. Only versions 1 and 2
/// are defined; any other is refused rather than guessed at.
const TTC_MAJOR_VERSION: usize = 4;
/// Byte offset of a collection header's font count.
const TTC_NUM_FONTS: usize = 8;
/// Byte offset of a collection header's first table-directory offset.
const TTC_OFFSETS: usize = 12;
/// The three single-font file tags: TrueType outlines, CFF outlines, and the
/// legacy Apple TrueType tag.
const SFNT_TAGS: [[u8; 4]; 3] = [[0x00, 0x01, 0x00, 0x00], *b"OTTO", *b"true"];

/// Where `index`'s table directory starts inside `data`, or `None` when the
/// blob is not a font file this index names one in.
pub(crate) fn table_directory(data: &[u8], index: u32) -> Option<usize> {
    let tag: [u8; 4] = data.get(0..4)?.try_into().ok()?;

    let start = if tag == TTC_TAG {
        let major_version = read_u16(data, TTC_MAJOR_VERSION)?;
        if major_version != 1 && major_version != 2 {
            return None;
        }
        let count = read_u32(data, TTC_NUM_FONTS)?;
        // The whole offsets array `count` implies must fit, not only the entry
        // `index` names: `read-fonts` reads a collection whose array does not
        // fit as an empty one, so it holds no face at any index.
        if TTC_OFFSETS.checked_add(usize::try_from(count).ok()?.checked_mul(4)?)? > data.len() {
            return None;
        }
        if index >= count {
            return None;
        }
        let entry = TTC_OFFSETS.checked_add(usize::try_from(index).ok()?.checked_mul(4)?)?;
        let inner = usize::try_from(read_u32(data, entry)?).ok()?;
        // The inner table directory is itself a single-font header, so it
        // carries one of the same tags as a single font at offset 0.
        let inner_tag: [u8; 4] = data.get(inner..inner.checked_add(4)?)?.try_into().ok()?;
        if !SFNT_TAGS.contains(&inner_tag) {
            return None;
        }
        inner
    } else {
        // A single font file holds exactly one face, so any other index names
        // nothing in it.
        if index != 0 || !SFNT_TAGS.contains(&tag) {
            return None;
        }
        0
    };

    // The directory's own header plus every record it claims must be inside
    // the blob; a truncated one reads back as no records at all rather than as
    // an error, which would lose the `head` table silently.
    let records = read_u16(data, start.checked_add(4)?)?;
    let end = start
        .checked_add(TABLE_DIRECTORY_LEN)?
        .checked_add(usize::from(records).checked_mul(TABLE_RECORD_LEN)?)?;

    (end <= data.len()).then_some(start)
}

/// Where the record for `tag` starts inside the table directory at
/// `directory`, or `None` when the directory names no such table.
///
/// The first record carrying the tag, which is the one the parser resolves it
/// to whether or not the directory is sorted.
pub(crate) fn table_record(data: &[u8], directory: usize, tag: [u8; 4]) -> Option<usize> {
    let records = read_u16(data, directory.checked_add(4)?)?;

    for index in 0..usize::from(records) {
        let record = directory
            .checked_add(TABLE_DIRECTORY_LEN)?
            .checked_add(index.checked_mul(TABLE_RECORD_LEN)?)?;
        let found: [u8; 4] = data.get(record..record.checked_add(4)?)?.try_into().ok()?;
        if found == tag {
            return Some(record);
        }
    }

    None
}

/// The units-per-em of the `head` table named by the directory at
/// `directory`, or `None` when there is no readable one.
pub(crate) fn head_units_per_em(data: &[u8], directory: usize) -> Option<u16> {
    let record = table_record(data, directory, HEAD_TAG)?;

    let offset = usize::try_from(read_u32(data, record.checked_add(8)?)?).ok()?;
    let length = usize::try_from(read_u32(data, record.checked_add(12)?)?).ok()?;
    let fits = offset != 0
        && length >= HEAD_TABLE_LEN
        && offset
            .checked_add(length)
            .is_some_and(|end| end <= data.len());
    if !fits {
        return None;
    }

    read_u16(data, offset.checked_add(HEAD_UNITS_PER_EM)?)
}

/// The big-endian `u16` at `at`, or `None` when it does not fit.
pub(crate) fn read_u16(data: &[u8], at: usize) -> Option<u16> {
    let bytes: [u8; 2] = data.get(at..at.checked_add(2)?)?.try_into().ok()?;
    Some(u16::from_be_bytes(bytes))
}

/// The big-endian `u32` at `at`, or `None` when it does not fit.
pub(crate) fn read_u32(data: &[u8], at: usize) -> Option<u32> {
    let bytes: [u8; 4] = data.get(at..at.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_be_bytes(bytes))
}

/// Where the table `tag` starts in `data`, when its record and its whole
/// extent fit.
pub(crate) fn table_start(data: &[u8], directory: usize, tag: [u8; 4]) -> Option<usize> {
    let record = table_record(data, directory, tag)?;
    let offset = usize::try_from(read_u32(data, record.checked_add(8)?)?).ok()?;
    let length = usize::try_from(read_u32(data, record.checked_add(12)?)?).ok()?;
    (offset.checked_add(length)? <= data.len()).then_some(offset)
}

/// Builders for the hand-made faces the unit tests read.
#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;

    use peniko::{Blob, FontData};

    /// A single-face sfnt holding `tables` (tag, bytes), table data 4-aligned.
    pub(crate) fn sfnt(tables: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
        let count = u16::try_from(tables.len()).unwrap();
        let mut out = vec![0x00, 0x01, 0x00, 0x00];
        out.extend(count.to_be_bytes());
        out.extend([0; 6]);
        let mut offset = 12 + 16 * tables.len();
        let mut data = Vec::new();
        for (tag, bytes) in tables {
            out.extend(tag);
            out.extend([0; 4]);
            out.extend(u32::try_from(offset).unwrap().to_be_bytes());
            out.extend(u32::try_from(bytes.len()).unwrap().to_be_bytes());
            let padded = bytes.len().div_ceil(4) * 4;
            data.extend(bytes);
            data.resize(data.len() + padded - bytes.len(), 0);
            offset += padded;
        }
        out.extend(data);
        out
    }

    pub(crate) fn head(units_per_em: u16) -> Vec<u8> {
        let mut head = vec![0; 54];
        head[18..20].copy_from_slice(&units_per_em.to_be_bytes());
        head
    }

    pub(crate) fn font(bytes: Vec<u8>) -> FontData {
        FontData::new(Blob::new(Arc::new(bytes)), 0)
    }

    /// A version 1 collection of two single-face sfnts, with the offsets of the
    /// two directories.
    fn collection(first: u16, second: u16) -> (Vec<u8>, [usize; 2]) {
        let faces = [first, second].map(|units| sfnt(&[(*b"head", head(units))]));
        let at = [20, 20 + faces[0].len()];
        let mut out = b"ttcf".to_vec();
        out.extend([0, 1, 0, 0]);
        out.extend(2_u32.to_be_bytes());
        for offset in at {
            out.extend(u32::try_from(offset).unwrap().to_be_bytes());
        }
        for (mut face, start) in faces.into_iter().zip(at) {
            // Table offsets count from the start of the file.
            let offset = u32::try_from(start + 28).unwrap();
            face[20..24].copy_from_slice(&offset.to_be_bytes());
            out.extend(face);
        }
        (out, at)
    }

    #[test]
    fn a_collection_index_selects_its_face() {
        let (data, at) = collection(1000, 2048);
        for (index, units) in [(0, 1000), (1, 2048)] {
            let directory = super::table_directory(&data, index).expect("a face");
            assert_eq!(directory, at[index as usize]);
            assert_eq!(super::head_units_per_em(&data, directory), Some(units));
        }
        assert_eq!(super::table_directory(&data, 2), None);
    }

    #[test]
    fn a_truncated_table_directory_is_refused() {
        let data = sfnt(&[(*b"head", head(1000))]);
        assert_eq!(super::table_directory(&data, 0), Some(0));
        // The header and one record take 28 bytes.
        for len in 0..28 {
            assert_eq!(super::table_directory(&data[..len], 0), None, "{len}");
        }
        assert_eq!(super::table_directory(&data[..28], 0), Some(0));
        assert_eq!(super::head_units_per_em(&data[..28], 0), None);
    }

    #[test]
    fn a_collection_offset_past_the_end_is_refused() {
        let (data, _) = collection(1000, 2048);
        for offset in [u32::try_from(data.len()).unwrap(), u32::MAX - 1, u32::MAX] {
            let mut data = data.clone();
            data[16..20].copy_from_slice(&offset.to_be_bytes());
            assert_eq!(super::table_directory(&data, 1), None, "{offset}");
            assert!(super::table_directory(&data, 0).is_some());
        }
    }

    #[test]
    fn a_head_shorter_than_units_per_em_has_none() {
        for len in [0, 18, 19, 20, 53] {
            let data = sfnt(&[(*b"head", vec![1; len])]);
            let directory = super::table_directory(&data, 0).expect("a directory");
            assert_eq!(super::head_units_per_em(&data, directory), None, "{len}");
        }
    }
}
