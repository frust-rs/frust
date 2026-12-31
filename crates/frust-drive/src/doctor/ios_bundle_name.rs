//! Whether an app's `ios/Runner/Info.plist` names the bundle after the app.
//! Apps scaffolded by earlier CLIs keep `CFBundleName = $(PRODUCT_NAME)`,
//! which expands to `Runner` in iOS system prompts. A difference is worth a
//! warning, never an error.
//!
//! Reads two small files, runs no process and never fails.

use std::fs;
use std::path::Path;

/// The value that expands to the Xcode target's name.
const PRODUCT_NAME: &str = "$(PRODUCT_NAME)";
/// The build setting the app template names the bundle with.
const DISPLAY_NAME_SETTING: &str = "FRUST_DISPLAY_NAME";

/// What an app's `CFBundleName` says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IosBundleName {
    /// Anything but `$(PRODUCT_NAME)`.
    Ok,
    /// `$(PRODUCT_NAME)`. `has_display_name_setting` is whether the Xcode
    /// project defines `FRUST_DISPLAY_NAME`, which decides the advice.
    ProductName { has_display_name_setting: bool },
}

impl IosBundleName {
    /// The `frust doctor` row.
    pub fn line(&self) -> String {
        match self {
            Self::Ok => "[\u{2713}] iOS bundle name: CFBundleName is not $(PRODUCT_NAME)".into(),
            Self::ProductName {
                has_display_name_setting,
            } => {
                let value = if *has_display_name_setting {
                    "$(FRUST_DISPLAY_NAME)"
                } else {
                    "the app's name"
                };
                format!(
                    "[!] iOS bundle name: CFBundleName in ios/Runner/Info.plist is \
                     $(PRODUCT_NAME), which iOS system prompts show as `Runner`; set it to {value}."
                )
            }
        }
    }
}

/// Reads the bundle name of the app at `project_root`; `None` when it has no
/// readable `ios/Runner/Info.plist`.
pub fn check_ios_bundle_name(project_root: &Path) -> Option<IosBundleName> {
    let ios = project_root.join("ios");
    let plist = fs::read_to_string(ios.join("Runner/Info.plist")).ok()?;
    if bundle_name(&without_comments(&plist)) != Some(PRODUCT_NAME) {
        return Some(IosBundleName::Ok);
    }
    let has_display_name_setting = fs::read_to_string(ios.join("Runner.xcodeproj/project.pbxproj"))
        .is_ok_and(|pbxproj| {
            pbxproj.lines().any(|line| {
                line.trim_start()
                    .strip_prefix(DISPLAY_NAME_SETTING)
                    .is_some_and(|rest| rest.trim_start().starts_with('='))
            })
        });
    Some(IosBundleName::ProductName {
        has_display_name_setting,
    })
}

/// The `<string>` following the `CFBundleName` key of an XML property list.
fn bundle_name(plist: &str) -> Option<&str> {
    let (_, after_key) = plist.split_once("<key>CFBundleName</key>")?;
    let value = after_key.trim_start().strip_prefix("<string>")?;
    value.split_once("</string>").map(|(value, _)| value.trim())
}

/// `xml` without its comments, so a commented-out key is not read.
fn without_comments(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some((before, comment)) = rest.split_once("<!--") {
        out.push_str(before);
        rest = comment.split_once("-->").map_or("", |(_, after)| after);
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn temp_dir(tag: &str) -> PathBuf {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "frust-drive-ios-bundle-name-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn plist(entry: &str) -> String {
        format!("<plist version=\"1.0\">\n<dict>\n{entry}\n</dict>\n</plist>\n")
    }

    fn named(value: &str) -> String {
        plist(&format!(
            "\t<key>CFBundleName</key>\n\t<string>{value}</string>"
        ))
    }

    fn check(tag: &str, plist: &str, pbxproj: Option<&str>) -> Option<IosBundleName> {
        let dir = temp_dir(tag);
        fs::create_dir_all(dir.join("ios/Runner")).unwrap();
        fs::write(dir.join("ios/Runner/Info.plist"), plist).unwrap();
        if let Some(pbxproj) = pbxproj {
            fs::create_dir_all(dir.join("ios/Runner.xcodeproj")).unwrap();
            fs::write(dir.join("ios/Runner.xcodeproj/project.pbxproj"), pbxproj).unwrap();
        }
        let out = check_ios_bundle_name(&dir);
        let _ = fs::remove_dir_all(&dir);
        out
    }

    #[test]
    fn product_name_warns_and_names_the_setting_the_project_defines() {
        let found = check(
            "setting",
            &named("$(PRODUCT_NAME)"),
            Some("\t\t\t\tFRUST_DISPLAY_NAME = \"Acme\";\n"),
        )
        .unwrap();
        let line = found.line();
        assert!(line.starts_with("[!] iOS bundle name: "), "{line}");
        assert!(line.ends_with("set it to $(FRUST_DISPLAY_NAME)."), "{line}");
    }

    #[test]
    fn product_name_without_the_setting_asks_for_the_apps_name() {
        for pbxproj in [None, Some("\t\t\t\tPRODUCT_NAME = \"$(TARGET_NAME)\";\n")] {
            let line = check("no-setting", &named("$(PRODUCT_NAME)"), pbxproj)
                .unwrap()
                .line();
            assert!(line.starts_with("[!] "), "{line}");
            assert!(line.ends_with("set it to the app's name."), "{line}");
        }
    }

    #[test]
    fn any_other_name_is_ok() {
        for text in [
            named("$(FRUST_DISPLAY_NAME)"),
            named("Acme"),
            plist(""),
            plist(
                "<!-- <key>CFBundleName</key><string>$(PRODUCT_NAME)</string> -->\n\
                 <key>CFBundleName</key><string>Acme</string>",
            ),
        ] {
            let found = check("ok", &text, None).unwrap();
            assert_eq!(found, IosBundleName::Ok, "{text}");
            assert!(found.line().starts_with("[\u{2713}] "));
        }
    }

    #[test]
    fn a_project_without_an_ios_plist_has_no_row() {
        let dir = temp_dir("no-ios");
        assert_eq!(check_ios_bundle_name(&dir), None);
        fs::create_dir_all(dir.join("ios")).unwrap();
        assert_eq!(check_ios_bundle_name(&dir), None);
        let _ = fs::remove_dir_all(&dir);
    }
}
