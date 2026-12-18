//! Two C ABI functions the playground's Native library page loads and calls.

/// The constant `probe_version` returns.
pub const VERSION: u32 = 7;

/// The probe's version number.
#[unsafe(no_mangle)]
pub extern "C" fn probe_version() -> u32 {
    VERSION
}

/// `a + b`, wrapping on overflow.
#[unsafe(no_mangle)]
pub extern "C" fn probe_add(a: i32, b: i32) -> i32 {
    a.wrapping_add(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exports_answer() {
        assert_eq!(probe_version(), VERSION);
        assert_eq!(probe_add(2, 3), 5);
        assert_eq!(probe_add(i32::MAX, 1), i32::MIN);
    }
}
