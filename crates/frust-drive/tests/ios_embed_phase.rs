//! Runs the rendered `Embed Frust bundle` script phase
//! (`crates/frust-drive/templates/app/ios.tmpl/Runner.xcodeproj/project.pbxproj.tmpl`)
//! under a fake Xcode environment: the script is extracted from a freshly
//! scaffolded project, unescaped, and run with `bash` against a temp
//! directory standing in for the staging area and the built products. The
//! signing case needs `codesign` and runs on macOS only; the rest needs only
//! `bash` and `rsync`, and is skipped (with a note) on a host without them.

#![cfg(unix)]

use frust_drive::scaffold::{FrustDependency, TemplateContext, generate};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

fn unique_temp_dir(tag: &str) -> PathBuf {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "frust-drive-ios-embed-phase-{tag}-{}-{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// The phase's shell script, unescaped from the rendered project file.
fn phase_script() -> String {
    let dest = unique_temp_dir("scaffold");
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
    let dest = dest.join("app");
    generate(&dest, &ctx, None, false, None).expect("scaffold generate");
    let pbxproj = fs::read_to_string(dest.join("ios/Runner.xcodeproj/project.pbxproj")).unwrap();
    let _ = fs::remove_dir_all(dest.parent().unwrap());

    let start = pbxproj
        .find("/* Embed Frust bundle */ = {")
        .expect("the rendered project carries the phase");
    let block = &pbxproj[start..];
    let block = &block[..block.find("\n\t\t};\n").unwrap()];
    assert!(block.contains("name = \"Embed Frust bundle\";"), "{block}");
    let line = block
        .lines()
        .find_map(|line| line.trim().strip_prefix("shellScript = \""))
        .expect("the phase has a script");
    let escaped = line.strip_suffix("\";").expect("one-line quoted script");
    unescape(escaped)
}

/// A pbxproj quoted string's content with its `\n`, `\"` and `\\` escapes
/// resolved.
fn unescape(escaped: &str) -> String {
    let mut out = String::with_capacity(escaped.len());
    let mut chars = escaped.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

fn have(tool: &str, arg: &str) -> bool {
    Command::new(tool)
        .arg(arg)
        .output()
        .is_ok_and(|out| out.status.success())
}

/// `bash` and `rsync`, which every case needs; `false` (with a note) when
/// the host lacks one.
fn tools_available() -> bool {
    let ok = have("bash", "--version") && have("rsync", "--version");
    if !ok {
        eprintln!("skipping: the phase script needs bash and rsync on this host");
    }
    ok
}

/// A fake Xcode build: the app project's `ios/` as `SRCROOT`, a products
/// directory as `TARGET_BUILD_DIR`, and a derived-files directory.
struct FakeBuild {
    root: PathBuf,
    script: PathBuf,
}

impl FakeBuild {
    fn new(tag: &str) -> Self {
        let root = unique_temp_dir(tag);
        fs::create_dir_all(root.join("app/ios")).unwrap();
        fs::create_dir_all(root.join("products/Runner.app")).unwrap();
        let script = root.join("phase.sh");
        fs::write(&script, phase_script()).unwrap();
        Self { root, script }
    }

    fn stage(&self) -> PathBuf {
        self.root.join("app/build/ios/bundle/iphonesimulator")
    }

    fn app(&self) -> PathBuf {
        self.root.join("products/Runner.app")
    }

    fn stage_framework(&self, name: &str) {
        let dir = self.stage().join(format!("Frameworks/{name}.framework"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(name), format!("binary of {name}")).unwrap();
        fs::write(dir.join("Info.plist"), "<plist/>").unwrap();
    }

    fn run(&self, signing: Option<&str>) -> (bool, String) {
        let mut cmd = Command::new("bash");
        cmd.arg(&self.script)
            .env("SRCROOT", self.root.join("app/ios"))
            .env("PLATFORM_NAME", "iphonesimulator")
            .env("TARGET_BUILD_DIR", self.root.join("products"))
            .env("FRAMEWORKS_FOLDER_PATH", "Runner.app/Frameworks")
            .env("UNLOCALIZED_RESOURCES_FOLDER_PATH", "Runner.app")
            .env("DERIVED_FILE_DIR", self.root.join("derived"));
        match signing {
            Some(identity) => cmd
                .env("EXPANDED_CODE_SIGN_IDENTITY", identity)
                .env("CODE_SIGNING_ALLOWED", "YES"),
            None => cmd
                .env("EXPANDED_CODE_SIGN_IDENTITY", "")
                .env("CODE_SIGNING_ALLOWED", "NO"),
        };
        let out = cmd.output().expect("bash runs");
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        (out.status.success(), text)
    }

    /// Every path under the app bundle, relative to it.
    fn app_tree(&self) -> BTreeSet<String> {
        fn walk(base: &Path, dir: &Path, out: &mut BTreeSet<String>) {
            for entry in fs::read_dir(dir).unwrap().filter_map(Result::ok) {
                let path = entry.path();
                out.insert(path.strip_prefix(base).unwrap().display().to_string());
                if path.is_dir() {
                    walk(base, &path, out);
                }
            }
        }
        let mut out = BTreeSet::new();
        walk(&self.app(), &self.app(), &mut out);
        out
    }
}

impl Drop for FakeBuild {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn staged_frameworks_and_assets_are_embedded() {
    if !tools_available() {
        return;
    }
    let build = FakeBuild::new("embed");
    build.stage_framework("Probe");
    build.stage_framework("KiloRaw");
    fs::create_dir_all(build.stage().join("frust_assets/img")).unwrap();
    fs::write(build.stage().join("frust_assets/img/a.png"), "png").unwrap();

    let (ok, output) = build.run(None);
    assert!(ok, "{output}");
    let app = build.app();
    assert_eq!(
        fs::read_to_string(app.join("Frameworks/Probe.framework/Probe")).unwrap(),
        "binary of Probe"
    );
    assert!(
        app.join("Frameworks/KiloRaw.framework/Info.plist")
            .is_file()
    );
    assert_eq!(
        fs::read_to_string(app.join("frust_assets/img/a.png")).unwrap(),
        "png"
    );
    for line in [
        "Embedded Probe.framework",
        "Embedded KiloRaw.framework",
        "Embedded frust_assets",
    ] {
        assert!(output.contains(line), "{line} missing:\n{output}");
    }
}

/// The phase embeds exactly what `assets::stage` writes: `manifest.txt` and
/// `files/<key>` land in the app's resources folder, beside a framework.
#[test]
fn assets_staged_by_the_driver_are_embedded() {
    if !tools_available() {
        return;
    }
    let build = FakeBuild::new("driver-assets");
    let project = build.root.join("app");
    fs::create_dir_all(project.join("assets/img")).unwrap();
    fs::write(project.join("assets/notes.txt"), "notes").unwrap();
    fs::write(project.join("assets/img/a.png"), "png").unwrap();
    let manifest = frust_drive::manifest::parse(
        "[app]\nname = \"a\"\norg = \"dev.f0x\"\n[assets]\ninclude = [\"assets/notes.txt\", \"assets/img/\"]\n",
    )
    .unwrap();
    let set = frust_drive::assets::collect(&project, &manifest).unwrap();
    frust_drive::assets::stage(&set, &build.stage().join("frust_assets")).unwrap();
    build.stage_framework("Probe");

    let (ok, output) = build.run(None);
    assert!(ok, "{output}");
    let app = build.app();
    let assets = app.join("frust_assets");
    let listing = fs::read_to_string(assets.join("manifest.txt")).unwrap();
    assert!(listing.contains("assets/notes.txt"), "{listing}");
    assert!(listing.contains("assets/img/a.png"), "{listing}");
    assert_eq!(
        fs::read_to_string(assets.join("files/assets/notes.txt")).unwrap(),
        "notes"
    );
    assert_eq!(
        fs::read_to_string(assets.join("files/assets/img/a.png")).unwrap(),
        "png"
    );
    assert!(app.join("Frameworks/Probe.framework/Probe").is_file());
    assert!(output.contains("Embedded frust_assets"), "{output}");

    // Unstaging through the driver removes them from the app on the next run.
    frust_drive::assets::unstage(&build.stage().join("frust_assets")).unwrap();
    let (ok, output) = build.run(None);
    assert!(ok, "{output}");
    assert!(!app.join("frust_assets").exists(), "{output}");
    assert!(app.join("Frameworks/Probe.framework/Probe").is_file());
}

#[test]
fn items_no_longer_staged_are_removed_but_foreign_frameworks_survive() {
    if !tools_available() {
        return;
    }
    let build = FakeBuild::new("remove");
    let app = build.app();
    // A framework the phase did not place (an SPM product, say).
    fs::create_dir_all(app.join("Frameworks/FrustEmbedding.framework")).unwrap();
    fs::write(
        app.join("Frameworks/FrustEmbedding.framework/FrustEmbedding"),
        "spm",
    )
    .unwrap();
    build.stage_framework("Probe");
    build.stage_framework("KiloRaw");
    fs::create_dir_all(build.stage().join("frust_assets")).unwrap();
    fs::write(build.stage().join("frust_assets/a.txt"), "a").unwrap();
    let (ok, output) = build.run(None);
    assert!(ok, "{output}");

    fs::remove_dir_all(build.stage().join("Frameworks/KiloRaw.framework")).unwrap();
    fs::remove_dir_all(build.stage().join("frust_assets")).unwrap();
    let (ok, output) = build.run(None);
    assert!(ok, "{output}");
    assert!(app.join("Frameworks/Probe.framework/Probe").is_file());
    assert!(
        !app.join("Frameworks/KiloRaw.framework").exists(),
        "{output}"
    );
    assert!(!app.join("frust_assets").exists(), "{output}");
    assert!(
        app.join("Frameworks/FrustEmbedding.framework/FrustEmbedding")
            .is_file(),
        "a framework the phase did not place must survive"
    );
    assert!(
        output.contains("Removed Runner.app/Frameworks/KiloRaw.framework"),
        "{output}"
    );

    // Unstaging everything removes the rest and still spares the foreign one.
    fs::remove_dir_all(build.stage()).unwrap();
    let (ok, output) = build.run(None);
    assert!(ok, "{output}");
    assert!(!app.join("Frameworks/Probe.framework").exists(), "{output}");
    assert!(app.join("Frameworks/FrustEmbedding.framework").is_dir());
}

#[test]
fn nothing_staged_changes_nothing() {
    if !tools_available() {
        return;
    }
    let build = FakeBuild::new("nothing");
    fs::write(build.app().join("Runner"), "exe").unwrap();
    let before = build.app_tree();
    let (ok, output) = build.run(None);
    assert!(ok, "{output}");
    assert_eq!(build.app_tree(), before);
    assert!(output.trim().is_empty(), "{output}");
    // A second run is just as quiet.
    let (ok, output) = build.run(None);
    assert!(ok && output.trim().is_empty(), "{output}");
}

/// With an identity and signing allowed, each embedded framework is signed;
/// the ad-hoc identity `-` stands in for a development one.
#[cfg(target_os = "macos")]
#[test]
fn embedded_frameworks_are_signed_when_signing_is_on() {
    if !tools_available() {
        return;
    }
    let build = FakeBuild::new("sign");
    let dir = build.stage().join("Frameworks/Probe.framework");
    fs::create_dir_all(&dir).unwrap();
    fs::copy("/usr/bin/true", dir.join("Probe")).unwrap();
    fs::write(
        dir.join("Info.plist"),
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \
         \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n<dict>\n\t<key>CFBundleExecutable</key>\n\t<string>Probe</string>\n\
         \t<key>CFBundleIdentifier</key>\n\t<string>dev.f0x.myapp.probe</string>\n\
         \t<key>CFBundlePackageType</key>\n\t<string>FMWK</string>\n</dict>\n</plist>\n",
    )
    .unwrap();

    let (ok, output) = build.run(Some("-"));
    assert!(ok, "{output}");
    let embedded = build.app().join("Frameworks/Probe.framework");
    let verify = Command::new("codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(&embedded)
        .output()
        .unwrap();
    assert!(
        verify.status.success(),
        "{}",
        String::from_utf8_lossy(&verify.stderr)
    );
}
