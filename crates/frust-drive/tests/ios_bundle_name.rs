//! The bundle name a scaffolded iOS app carries.
//!
//! System prompts (the web sign-in session's, for one) name the app by
//! `CFBundleName`. The scaffold's only target is `Runner`, so a name taken
//! from `$(PRODUCT_NAME)` would be `Runner` in every app.

use std::fs;

use frust_drive::scaffold::{self, FrustDependency, TemplateContext};

/// The `<string>` value that follows `key` in an XML plist.
fn plist_string<'a>(plist: &'a str, key: &str) -> &'a str {
    let (_, after) = plist
        .split_once(&format!("<key>{key}</key>"))
        .unwrap_or_else(|| panic!("no {key} in {plist}"));
    after
        .trim_start()
        .strip_prefix("<string>")
        .and_then(|value| value.split_once("</string>"))
        .unwrap_or_else(|| panic!("{key} has no string value in {plist}"))
        .0
}

#[test]
fn scaffolded_ios_bundle_name_is_the_display_name() {
    let dest = std::env::temp_dir().join(format!("frust-ios-bundle-name-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dest);
    let ctx = TemplateContext {
        project_name: "my_app".into(),
        title_case_name: "My App".into(),
        org: "dev.f0x".into(),
        description: "A new Frust application.".into(),
        frust_version: "0.1.0".into(),
        frust: FrustDependency::Path("/path/to/frust".into()),
        deeplink_scheme: None,
        deeplink_host: None,
    };

    scaffold::generate(&dest, &ctx, None, false, None).unwrap();

    let plist = fs::read_to_string(dest.join("ios/Runner/Info.plist")).unwrap();
    assert_eq!(
        plist_string(&plist, "CFBundleName"),
        "$(FRUST_DISPLAY_NAME)"
    );

    // The setting the name expands from is defined in all three
    // configurations, and the product is still named after the target.
    let pbxproj = fs::read_to_string(dest.join("ios/Runner.xcodeproj/project.pbxproj")).unwrap();
    assert_eq!(
        pbxproj.matches("FRUST_DISPLAY_NAME = \"My App\";").count(),
        3,
        "{pbxproj}"
    );
    assert_eq!(
        pbxproj
            .matches("PRODUCT_NAME = \"$(TARGET_NAME)\";")
            .count(),
        3,
        "{pbxproj}"
    );
    assert_eq!(pbxproj.matches("PRODUCT_NAME = ").count(), 3, "{pbxproj}");

    let _ = fs::remove_dir_all(&dest);
}
