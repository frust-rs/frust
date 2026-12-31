//! Source-scan pin of the hand-declared Core Foundation and ImageIO symbols in
//! `src/apple_auxiliary.rs`. That file compiles on Apple targets only, so this scan lets every
//! host see a declaration drift. Same shape as `kotlin_contract.rs`: a plain `std::fs` scan, not
//! a parser.

use std::fs;
use std::path::Path;

/// `text` with all whitespace and trailing argument commas removed, so formatting does not
/// matter.
fn squeeze(text: &str) -> String {
    let joined: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    joined.replace(",)", ")")
}

/// The squeezed source before its test module, which declares its own encoder symbols.
fn shipped() -> String {
    let full = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/apple_auxiliary.rs");
    let text = fs::read_to_string(&full).unwrap_or_else(|e| panic!("{}: {e}", full.display()));
    let source = squeeze(&text);
    let end = source
        .find("#[cfg(test)]modtests")
        .expect("the test module");
    source[..end].to_owned()
}

#[test]
fn the_extern_functions_keep_their_declared_signatures() {
    let source = shipped();
    for declaration in [
        "fn CFGetTypeID(cf: &CFType) -> usize;",
        "fn CFDataGetTypeID() -> usize;",
        "fn CFDataGetLength(data: &CFType) -> isize;",
        "fn CFDataGetBytePtr(data: &CFType) -> *const u8;",
        "fn CGImageSourceCopyAuxiliaryDataInfoAtIndex(isrc: &CFType, index: usize, \
         auxiliary_image_data_type: &CFString) -> Option<NonNull<CFDictionary>>;",
        "fn CGImageMetadataGetTypeID() -> usize;",
        "fn CGImageMetadataCreateXMPData(metadata: &CFType, options: *const c_void) \
         -> Option<NonNull<CFType>>;",
    ] {
        assert!(
            source.contains(&squeeze(declaration)),
            "missing or changed: {declaration}"
        );
    }
    assert_eq!(source.matches("fnCF").count(), 4);
    assert_eq!(source.matches("fnCG").count(), 3);
}

#[test]
fn every_key_is_declared_and_read() {
    let source = shipped();
    let info = ["Data", "DataDescription", "Metadata"];
    let types = [
        "Disparity",
        "Depth",
        "PortraitEffectsMatte",
        "SemanticSegmentationHairMatte",
        "SemanticSegmentationSkinMatte",
        "SemanticSegmentationTeethMatte",
        "SemanticSegmentationGlassesMatte",
        "SemanticSegmentationSkyMatte",
    ];
    let names = info
        .iter()
        .map(|n| format!("kCGImageAuxiliaryDataInfo{n}"))
        .chain(
            types
                .iter()
                .map(|n| format!("kCGImageAuxiliaryDataType{n}")),
        );
    for name in names {
        assert!(
            source.contains(&format!("static{name}:&'staticCFString;")),
            "{name} is not declared"
        );
        // Declared once and used at least once. `DataInfoData` also starts
        // `DataInfoDataDescription`, so only whole names count.
        let uses = source
            .split(&name)
            .skip(1)
            .filter(|rest| !rest.starts_with(|c: char| c.is_alphanumeric()))
            .count();
        assert!(uses >= 2, "{name} is declared but not read");
    }
    assert_eq!(source.matches("statickCG").count(), 11);
}
