//! Fixture native library: one C-ABI function, so the cdylib exports something.

/// Returns the fixture codec version.
#[unsafe(no_mangle)]
pub extern "C" fn frust_ext_fixture_codec_version() -> u32 {
    1
}
