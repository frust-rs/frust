//! Tripwire for the Android main activity's `android:configChanges` value in
//! the scaffold template manifest. Google Play's adaptive-quality rule needs
//! the activity to keep its state through fold, unfold, rotation and split
//! screen resize, so the attribute must declare `smallestScreenSize`,
//! `screenLayout` and `density` in addition to the historical tokens. Without
//! them Android recreates the activity on a resize and frust rebuilds the app
//! from scratch.

use std::fs;
use std::path::PathBuf;

const REQUIRED_TOKENS: [&str; 10] = [
    "orientation",
    "screenSize",
    "smallestScreenSize",
    "screenLayout",
    "density",
    "keyboard",
    "keyboardHidden",
    "navigation",
    "uiMode",
    "fontScale",
];

#[test]
fn template_manifest_declares_every_config_change_token() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("templates/app/android.tmpl/app/src/main/AndroidManifest.xml.tmpl");
    let manifest =
        fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));

    let marker = "android:configChanges=\"";
    let start = manifest
        .find(marker)
        .unwrap_or_else(|| panic!("no android:configChanges in {}", path.display()))
        + marker.len();
    let end = start
        + manifest[start..]
            .find('"')
            .unwrap_or_else(|| panic!("unterminated configChanges in {}", path.display()));
    let value = &manifest[start..end];

    let declared: Vec<&str> = value.split('|').collect();
    for token in REQUIRED_TOKENS {
        assert!(
            declared.contains(&token),
            "android:configChanges is missing `{token}`: `{value}`"
        );
    }
}
