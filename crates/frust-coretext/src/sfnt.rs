//! The `sfnt` table reads the face checks and the variation instances rest on:
//! the table directory of a font file or collection, a table's record and
//! extent, `head.unitsPerEm`, and big-endian integers. Every read is bounds
//! checked: the bytes come from a font.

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
/// are defined; anything else is a collection this backend does not
/// understand and refuses rather than guesses at.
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
        // The full offsets array `count` implies — not just the one entry this
        // index names — must fit inside the blob before any entry in it is
        // trusted. `read-fonts`' own `TTCHeader::table_directory_offsets()`
        // makes the same check, but fails open on a miss: a `numFonts` too
        // large for the blob does not error, it silently yields an *empty*
        // array, so `CollectionRef::get` returns `InvalidCollectionIndex` and
        // `glifo`'s `FontRef::from_index(..).unwrap()` aborts the process
        // (panic=abort) rather than returning an `EngineError`. Checking the
        // array's own fit here — before `index >= count` even runs — is what
        // keeps this gate from accepting a blob whose one requested entry
        // happens to lie inside a header `read-fonts` itself would refuse.
        if TTC_OFFSETS.checked_add(usize::try_from(count).ok()?.checked_mul(4)?)? > data.len() {
            return None;
        }
        if index >= count {
            return None;
        }
        let entry = TTC_OFFSETS.checked_add(usize::try_from(index).ok()?.checked_mul(4)?)?;
        let inner = usize::try_from(read_u32(data, entry)?).ok()?;
        // The inner table directory is itself a single-font header, so it
        // must carry the same known sfnt tag the single-font branch checks
        // at offset 0 — otherwise the bound check above validates a
        // directory `glifo` would refuse to parse.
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
}
