//! In-place edits that bring an already-scaffolded app's platform project up
//! to what `frust create` renders today, for the pieces a build depends on.
//!
//! [`ensure_ios_embed_phase`] adds the Runner target's `Embed Frust bundle`
//! script phase, which copies the frameworks native-library staging writes
//! under `build/ios/bundle/<sdk>` into `Runner.app`. The inserted object is
//! taken from the embedded template itself, so a wired project and a fresh
//! one carry byte-identical phases. The project file is edited with the
//! `plugin::apply` pbxproj scanner and written at most once.
//!
//! [`ensure_android_assets_dir`] adds the staged assets directory
//! (`build/android/assets`) to the main source set of
//! `android/app/build.gradle.kts`, with the lines copied from the embedded
//! template, inserted after the `jniLibs` source-set line.
//!
//! [`ensure_project_hooks`] decides which of the two a device lane needs,
//! from what the app declares, and applies it. Every front-end that runs or
//! builds an app on Android or iOS (the CLI's run and build lanes, the
//! workbench's device sessions) goes through it, so they cannot drift apart.

use std::fs;
use std::ops::Range;
use std::path::Path;

use crate::devices::Platform;
use crate::manifest;
use crate::native_libs;
use crate::packages::GraphLocator;
use crate::plugin::apply::{
    PBXPROJ_REL, line_start_of, pbx_code_bytes, pbx_lookup, pbx_mint_id, pbx_next_id_counter,
    pbx_objects, pbx_section_range, pbx_statements, pbx_strip_comments,
};

/// Adds the one-time project hook `platform`'s lane needs to the app at
/// `project_dir`, sending one line to `on_line` when it edits a file:
///
/// - [`Platform::Android`]: when the app declares assets, the Gradle assets
///   lines ([`ensure_android_assets_dir`]). Assets are declared in
///   `frust.toml` alone, so no dependency graph is read. The Xcode project
///   is never read or edited.
/// - [`Platform::Ios`]: when the app declares assets or any native library,
///   the `Embed Frust bundle` phase ([`ensure_ios_embed_phase`]). The
///   libraries are resolved through `locator`; a graph that cannot be read
///   leaves the plugins' libraries unknown, and the phase is then added only
///   when `frust.toml` itself declares a library (or assets). The lane that
///   follows reports the unreadable graph itself, so this adds no line about
///   it. The Gradle script is never read or edited.
///
/// An app without a `frust.toml`, or declaring nothing the lane needs, is
/// left alone. A project file the edit cannot parse is an error
/// ([`WiringError`], naming [`MIGRATION_DOC`]) and stays unchanged; so is a
/// `frust.toml` that cannot be read, or libraries that fail to resolve.
pub fn ensure_project_hooks(
    project_dir: &Path,
    platform: Platform,
    locator: &dyn GraphLocator,
    on_line: &mut dyn FnMut(&str),
) -> anyhow::Result<()> {
    let Some(manifest) = manifest::load_optional(project_dir)? else {
        return Ok(());
    };
    // Assets are declared in frust.toml alone, so the graph never matters.
    let no_assets = manifest
        .assets
        .as_ref()
        .is_none_or(|assets| assets.include.is_empty());
    match platform {
        Platform::Android => {
            if no_assets {
                return Ok(());
            }
            if ensure_android_assets_dir(project_dir)? == WiringOutcome::Applied {
                on_line(&format!(
                    "Added the assets source directory to {APP_BUILD_GRADLE_REL}"
                ));
            }
        }
        Platform::Ios => {
            let resolution = native_libs::resolve_from(project_dir, &manifest, locator)?;
            let no_library = if resolution.is_complete() {
                resolution.libraries.is_empty()
            } else {
                manifest.native_library.is_empty()
            };
            if no_library && no_assets {
                return Ok(());
            }
            if ensure_ios_embed_phase(project_dir)? == WiringOutcome::Applied {
                on_line(&format!(
                    "Added the `{EMBED_PHASE_NAME}` build phase to {PBXPROJ_REL}"
                ));
            }
        }
    }
    Ok(())
}

/// The script phase's `name`, which is how an existing one is recognised.
pub const EMBED_PHASE_NAME: &str = "Embed Frust bundle";

/// The phase's object id in the template, and in a wired project unless the
/// project already uses that id for something else.
pub const EMBED_PHASE_ID: &str = "ABCDABCDABCDABCDABCD0028";

/// The document holding the manual recipe an error points to.
pub const MIGRATION_DOC: &str = "docs/development/migrating-scaffolded-apps.md";

/// The template file the phase object is read from.
const PBXPROJ_TEMPLATE: &str = "ios.tmpl/Runner.xcodeproj/project.pbxproj.tmpl";

const SCRIPT_SECTION: &str = "PBXShellScriptBuildPhase";

/// What [`ensure_ios_embed_phase`] found or did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WiringOutcome {
    /// The phase exists and the Runner target lists it; nothing was written.
    AlreadyPresent,
    /// The project file was edited.
    Applied,
    /// The project has no `ios/Runner.xcodeproj/project.pbxproj`.
    NoIosProject,
    /// The project has no `android/app/build.gradle.kts`.
    NoAndroidProject,
}

/// Why a project file could not be edited. The file is unchanged.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WiringError {
    /// The project file does not have the shape the edit needs.
    #[error(
        "could not add the `{EMBED_PHASE_NAME}` build phase to `{PBXPROJ_REL}`: {reason}. The \
         file was not changed; add the phase by hand as {MIGRATION_DOC} describes"
    )]
    Unparsable {
        /// What is missing or malformed.
        reason: String,
    },
    /// The Gradle script does not have the shape the edit needs.
    #[error(
        "could not add the assets source directory to `{APP_BUILD_GRADLE_REL}`: {reason}. The \
         file was not changed; add it by hand as {MIGRATION_DOC} describes"
    )]
    GradleUnrecognised {
        /// What is missing.
        reason: String,
    },
    /// Reading or writing the project file failed.
    #[error("{action} `{file}`: {message}")]
    Io {
        /// The project-relative file.
        file: &'static str,
        /// `reading` or `writing`.
        action: &'static str,
        /// The I/O error.
        message: String,
    },
}

fn unparsable(reason: impl Into<String>) -> WiringError {
    WiringError::Unparsable {
        reason: reason.into(),
    }
}

/// Makes sure the app at `project_dir` has the `Embed Frust bundle` phase as
/// a build phase of its Runner target, adding it (as the last phase) when it
/// is absent. A project whose file cannot be parsed, or that has no Runner
/// target, is [`WiringError::Unparsable`] and stays unchanged.
pub fn ensure_ios_embed_phase(project_dir: &Path) -> Result<WiringOutcome, WiringError> {
    let path = project_dir.join(PBXPROJ_REL);
    if !path.is_file() {
        return Ok(WiringOutcome::NoIosProject);
    }
    let io = |action| {
        move |err: std::io::Error| WiringError::Io {
            file: PBXPROJ_REL,
            action,
            message: err.to_string(),
        }
    };
    let src = fs::read_to_string(&path).map_err(io("reading"))?;
    let Some(out) = with_embed_phase(&src)? else {
        return Ok(WiringOutcome::AlreadyPresent);
    };
    if find_embed_phase(&out)?.is_none_or(|phase| !phase.listed) {
        return Err(unparsable("the edited file did not show the phase"));
    }
    fs::write(&path, &out).map_err(io("writing"))?;
    let written = fs::read_to_string(&path).map_err(io("reading"))?;
    if written != out {
        let _ = fs::write(&path, &src);
        return Err(WiringError::Io {
            file: PBXPROJ_REL,
            action: "confirming",
            message: "the file read back differs from what was written; restored it".into(),
        });
    }
    Ok(WiringOutcome::Applied)
}

/// The phase object exactly as the template renders it, for object id `id`.
pub fn embed_phase_block(id: &str) -> String {
    let template = crate::scaffold::embedded_app_template_text(PBXPROJ_TEMPLATE)
        .expect("the app template embeds its project file");
    let start_marker = format!("\t\t{EMBED_PHASE_ID} /* {EMBED_PHASE_NAME} */ = {{\n");
    let start = template
        .find(&start_marker)
        .expect("the template carries the embed phase");
    let len = template[start..]
        .find("\n\t\t};\n")
        .expect("the embed phase object is closed")
        + "\n\t\t};\n".len();
    template[start..start + len].replacen(EMBED_PHASE_ID, id, 1)
}

/// The Runner target's `buildPhases` entry naming phase `id`.
fn embed_phase_entry(indent: &str, id: &str) -> String {
    format!("{indent}\t{id} /* {EMBED_PHASE_NAME} */,\n")
}

/// Where the phase stands in pbxproj text.
struct EmbedPhase {
    id: String,
    /// Whether the Runner target's `buildPhases` lists it.
    listed: bool,
}

/// `src` with the phase added, or `None` when it is already complete.
fn with_embed_phase(src: &str) -> Result<Option<String>, WiringError> {
    // The whole file must balance, not only the sections edited here.
    pbx_objects(src, 0..src.len())
        .map_err(|_| unparsable("it does not parse as an Xcode project file"))?;
    match find_embed_phase(src)? {
        Some(phase) if phase.listed => Ok(None),
        Some(phase) => insert_runner_entry(src, &phase.id).map(Some),
        None => {
            let id = if src.contains(EMBED_PHASE_ID) {
                pbx_mint_id(src, pbx_next_id_counter(src))
                    .map_err(|err| unparsable(err.to_string()))?
            } else {
                EMBED_PHASE_ID.to_string()
            };
            let anchor = format!("/* End {SCRIPT_SECTION} section */");
            let at = src
                .find(&anchor)
                .ok_or_else(|| unparsable(format!("it has no {SCRIPT_SECTION} section")))?;
            let at = line_start_of(src, at);
            let mut out = String::with_capacity(src.len() + 2048);
            out.push_str(&src[..at]);
            out.push_str(&embed_phase_block(&id));
            out.push_str(&src[at..]);
            insert_runner_entry(&out, &id).map(Some)
        }
    }
}

/// The phase object named [`EMBED_PHASE_NAME`], if any, and whether the
/// Runner target lists it.
fn find_embed_phase(src: &str) -> Result<Option<EmbedPhase>, WiringError> {
    let malformed = |_| unparsable("it does not parse as an Xcode project file");
    let section = pbx_section_range(src, SCRIPT_SECTION)
        .map_err(|_| unparsable(format!("it has no {SCRIPT_SECTION} section")))?;
    let mut found = None;
    for object in pbx_objects(src, section).map_err(malformed)? {
        let statements = pbx_statements(src, object.body).map_err(malformed)?;
        if pbx_lookup(src, &statements, "name").as_deref() == Some(EMBED_PHASE_NAME) {
            found = Some(object.id);
            break;
        }
    }
    let Some(id) = found else {
        return Ok(None);
    };
    let list = runner_build_phases(src)?;
    let listed = pbx_strip_comments(&src[list])
        .split(',')
        .any(|entry| entry.trim() == id);
    Ok(Some(EmbedPhase { id, listed }))
}

/// The bytes between the Runner target's `buildPhases = (` and its `)`.
fn runner_build_phases(src: &str) -> Result<Range<usize>, WiringError> {
    let malformed = |_| unparsable("it does not parse as an Xcode project file");
    let section = pbx_section_range(src, "PBXNativeTarget")
        .map_err(|_| unparsable("it has no PBXNativeTarget section"))?;
    for object in pbx_objects(src, section).map_err(malformed)? {
        let statements = pbx_statements(src, object.body).map_err(malformed)?;
        if pbx_lookup(src, &statements, "name").as_deref() != Some("Runner") {
            continue;
        }
        let phases = statements
            .iter()
            .find(|s| s.key == "buildPhases")
            .ok_or_else(|| unparsable("the Runner target has no buildPhases list"))?;
        let code = pbx_code_bytes(src, phases.value.clone());
        let mut significant = code.iter().filter(|(_, b)| !b.is_ascii_whitespace());
        let open = significant.next().filter(|(_, b)| *b == b'(');
        let close = significant.next_back().filter(|(_, b)| *b == b')');
        return match (open, close) {
            (Some((open, _)), Some((close, _))) => Ok(open + 1..*close),
            _ => Err(unparsable("the Runner target's buildPhases is not a list")),
        };
    }
    Err(unparsable("it has no Runner target"))
}

/// `src` with phase `id` appended to the Runner target's `buildPhases`, on
/// its own line before the list's closing `);`.
fn insert_runner_entry(src: &str, id: &str) -> Result<String, WiringError> {
    let list = runner_build_phases(src)?;
    let close = list.end;
    let line_start = line_start_of(src, close);
    let indent = &src[line_start..close];
    if !indent.trim().is_empty() || line_start <= list.start {
        return Err(unparsable(
            "the Runner target's buildPhases list is not written one entry per line",
        ));
    }
    let mut out = String::with_capacity(src.len() + 64);
    out.push_str(&src[..line_start]);
    out.push_str(&embed_phase_entry(indent, id));
    out.push_str(&src[line_start..]);
    Ok(out)
}

/// The app module's Gradle script, relative to the project directory.
pub const APP_BUILD_GRADLE_REL: &str = "android/app/build.gradle.kts";

/// The statement that adds the staged assets directory to the main source
/// set, as the template writes it.
pub const ANDROID_ASSETS_STATEMENT: &str =
    "sourceSets.getByName(\"main\").assets.srcDir(\"../../build/android/assets\")";

/// The statement that makes AAPT package every asset name but those starting
/// with `.`, as the template writes it. Without it a directory whose name
/// starts with `_` is dropped from the APK.
pub const ANDROID_ASSETS_PATTERN_STATEMENT: &str =
    "androidResources.ignoreAssetsPatterns += \"!.*\"";

/// The start of the `jniLibs` source-set line the assets lines follow.
const JNI_LIBS_PREFIX: &str = "sourceSets.getByName(\"main\").jniLibs";

/// The template the Gradle lines are read from.
const GRADLE_TEMPLATE: &str = "android.tmpl/app/build.gradle.kts.tmpl";

/// The statements [`ensure_android_assets_dir`] makes sure of, in template
/// order.
const ANDROID_ASSETS_STATEMENTS: [&str; 2] =
    [ANDROID_ASSETS_STATEMENT, ANDROID_ASSETS_PATTERN_STATEMENT];

/// The lines the template writes for `statement`: the comment lines directly
/// above it, then its own line, each ending in `\n`.
pub fn android_gradle_lines(statement: &str) -> String {
    let template = crate::scaffold::embedded_app_template_text(GRADLE_TEMPLATE)
        .expect("the app template embeds its Gradle script");
    let lines: Vec<&str> = template.split_inclusive('\n').collect();
    let at = lines
        .iter()
        .position(|line| line.trim() == statement)
        .expect("the template carries the statement");
    let start = lines[..at]
        .iter()
        .rposition(|line| !line.trim_start().starts_with("//"))
        .map_or(0, |code| code + 1);
    lines[start..=at].concat()
}

/// Whether `src` has `statement` on a line of its own, outside a comment.
fn has_statement(src: &str, statement: &str) -> bool {
    src.lines().any(|line| line.trim() == statement)
}

/// The byte offset just past the first line of `src` (at or after `from`)
/// that `matches`, its trimmed text.
fn line_end_after(src: &str, from: usize, matches: impl Fn(&str) -> bool) -> Option<usize> {
    let mut offset = 0;
    src.split_inclusive('\n').find_map(|line| {
        offset += line.len();
        (offset > from && matches(line.trim())).then_some(offset)
    })
}

/// `src` with the assets lines it lacks inserted in template order: after
/// the `jniLibs` source-set line, or after the assets statement before them
/// when it is already there. `None` when it has them all.
fn with_android_assets_dir(src: &str) -> Result<Option<String>, WiringError> {
    if ANDROID_ASSETS_STATEMENTS
        .iter()
        .all(|statement| has_statement(src, statement))
    {
        return Ok(None);
    }
    let mut out = src.to_owned();
    let mut at =
        line_end_after(&out, 0, |line| line.starts_with(JNI_LIBS_PREFIX)).ok_or_else(|| {
            WiringError::GradleUnrecognised {
                reason: format!("it has no `{JNI_LIBS_PREFIX}` source-set line to add it after"),
            }
        })?;
    for statement in ANDROID_ASSETS_STATEMENTS {
        if has_statement(&out, statement) {
            if let Some(end) = line_end_after(&out, at, |line| line == statement) {
                at = end;
            }
            continue;
        }
        if !out[..at].ends_with('\n') {
            out.insert(at, '\n');
            at += 1;
        }
        let lines = android_gradle_lines(statement);
        out.insert_str(at, &lines);
        at += lines.len();
    }
    Ok(Some(out))
}

/// Makes sure the app at `project_dir` packages the staged assets directory:
/// adds `build/android/assets` to the main source set of
/// `android/app/build.gradle.kts`, beside the default `src/main/assets`, and
/// the asset ignore pattern that keeps `_`-prefixed directories, with the
/// lines a fresh `frust create` writes, after the `jniLibs` source-set line.
/// Idempotent. A script without that `jniLibs` line is
/// [`WiringError::GradleUnrecognised`] and stays unchanged.
pub fn ensure_android_assets_dir(project_dir: &Path) -> Result<WiringOutcome, WiringError> {
    let path = project_dir.join(APP_BUILD_GRADLE_REL);
    if !path.is_file() {
        return Ok(WiringOutcome::NoAndroidProject);
    }
    let io = |action| {
        move |err: std::io::Error| WiringError::Io {
            file: APP_BUILD_GRADLE_REL,
            action,
            message: err.to_string(),
        }
    };
    let src = fs::read_to_string(&path).map_err(io("reading"))?;
    let Some(out) = with_android_assets_dir(&src)? else {
        return Ok(WiringOutcome::AlreadyPresent);
    };
    fs::write(&path, &out).map_err(io("writing"))?;
    Ok(WiringOutcome::Applied)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin::apply::tests::assert_pbxproj_well_formed;
    use crate::scaffold::{self, TemplateContext};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// The iOS project template as it was before the embed phase existed,
    /// rendered for an app named `my_app`.
    fn old_pbxproj() -> String {
        OLD_PBXPROJ_TMPL
            .replace("{{ project_name }}", "my_app")
            .replace("{{ title_case_name }}", "My App")
            .replace("{{ iosIdentifier }}", "dev.f0x.myApp")
    }

    fn temp_dir(tag: &str) -> PathBuf {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "frust-drive-project-wiring-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("ios/Runner.xcodeproj")).unwrap();
        dir
    }

    fn project_with(tag: &str, pbxproj: &str) -> PathBuf {
        let dir = temp_dir(tag);
        fs::write(dir.join(PBXPROJ_REL), pbxproj).unwrap();
        dir
    }

    fn fresh_pbxproj() -> String {
        let dest = temp_dir("fresh-scaffold");
        let _ = fs::remove_dir_all(&dest);
        let ctx = TemplateContext {
            project_name: "my_app".into(),
            title_case_name: "My App".into(),
            org: "dev.f0x".into(),
            description: "A new Frust application.".into(),
            frust_version: "0.1.0".into(),
            frust: scaffold::FrustDependency::Path("/nonexistent/frust".into()),
            deeplink_scheme: None,
            deeplink_host: None,
        };
        scaffold::generate(&dest, &ctx, None, false, None).unwrap();
        let text = fs::read_to_string(dest.join(PBXPROJ_REL)).unwrap();
        let _ = fs::remove_dir_all(&dest);
        text
    }

    #[test]
    fn an_old_project_gains_the_template_phase() {
        let dir = project_with("old", &old_pbxproj());
        assert_eq!(
            ensure_ios_embed_phase(&dir).unwrap(),
            WiringOutcome::Applied
        );
        let wired = fs::read_to_string(dir.join(PBXPROJ_REL)).unwrap();
        assert_pbxproj_well_formed(&wired);

        let fresh = fresh_pbxproj();
        let block = embed_phase_block(EMBED_PHASE_ID);
        assert!(
            fresh.contains(&block),
            "the template renders the block verbatim"
        );
        assert!(wired.contains(&block), "{wired}");
        let entry = embed_phase_entry("\t\t\t", EMBED_PHASE_ID);
        let last = format!("{entry}\t\t\t);\n\t\t\tbuildRules");
        assert!(fresh.contains(&last), "{fresh}");
        assert!(wired.contains(&last), "{wired}");
        // Only the phase was added: the wired project is the fresh one.
        assert_eq!(wired, fresh);

        let before = wired.clone();
        assert_eq!(
            ensure_ios_embed_phase(&dir).unwrap(),
            WiringOutcome::AlreadyPresent
        );
        assert_eq!(fs::read_to_string(dir.join(PBXPROJ_REL)).unwrap(), before);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_fresh_project_is_already_wired() {
        let fresh = fresh_pbxproj();
        let dir = project_with("fresh", &fresh);
        assert_eq!(
            ensure_ios_embed_phase(&dir).unwrap(),
            WiringOutcome::AlreadyPresent
        );
        assert_eq!(fs::read_to_string(dir.join(PBXPROJ_REL)).unwrap(), fresh);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_taken_id_is_replaced_by_a_minted_one() {
        let old = old_pbxproj().replace(
            "/* End PBXFileReference section */",
            "\t\tABCDABCDABCDABCDABCD0028 /* Extra.swift */ = {isa = PBXFileReference; \
             path = Extra.swift; sourceTree = \"<group>\"; };\n/* End PBXFileReference section */",
        );
        let old = old.replace(
            "\t\t\t\tABCDABCDABCDABCDABCD0017 /* Assets.xcassets */,\n",
            "\t\t\t\tABCDABCDABCDABCDABCD0017 /* Assets.xcassets */,\n\t\t\t\tABCDABCDABCDABCDABCD0028 /* Extra.swift */,\n",
        );
        let dir = project_with("taken", &old);
        assert_eq!(
            ensure_ios_embed_phase(&dir).unwrap(),
            WiringOutcome::Applied
        );
        let wired = fs::read_to_string(dir.join(PBXPROJ_REL)).unwrap();
        assert!(wired.contains(&embed_phase_block("ABCDABCDABCDABCDABCD0034")));
        assert_pbxproj_well_formed(&wired);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unlisted_phase_is_listed() {
        let fresh = fresh_pbxproj();
        let unlisted = fresh.replace(&embed_phase_entry("\t\t\t", EMBED_PHASE_ID), "");
        let dir = project_with("unlisted", &unlisted);
        assert_eq!(
            ensure_ios_embed_phase(&dir).unwrap(),
            WiringOutcome::Applied
        );
        assert_eq!(fs::read_to_string(dir.join(PBXPROJ_REL)).unwrap(), fresh);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unparsable_projects_are_refused_and_unchanged() {
        let old = old_pbxproj();
        let cases = [
            ("truncated", old[..old.len() / 2].to_string()),
            (
                "no-runner",
                old.replace("\t\t\tname = Runner;\n", "\t\t\tname = Other;\n"),
            ),
            (
                "unbalanced",
                old.replace(
                    "\t\t\tisa = PBXNativeTarget;\n",
                    "\t\t\tisa = PBXNativeTarget; {\n",
                ),
            ),
        ];
        for (tag, text) in cases {
            let dir = project_with(tag, &text);
            let err = ensure_ios_embed_phase(&dir)
                .err()
                .unwrap_or_else(|| panic!("{tag} was accepted"));
            assert!(
                matches!(err, WiringError::Unparsable { .. }),
                "{tag}: {err}"
            );
            assert!(err.to_string().contains(MIGRATION_DOC), "{err}");
            assert_eq!(
                fs::read_to_string(dir.join(PBXPROJ_REL)).unwrap(),
                text,
                "{tag}"
            );
            let _ = fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn no_ios_project_is_reported() {
        let dir = temp_dir("no-ios");
        fs::remove_dir_all(dir.join("ios")).unwrap();
        assert_eq!(
            ensure_ios_embed_phase(&dir).unwrap(),
            WiringOutcome::NoIosProject
        );
        let _ = fs::remove_dir_all(&dir);
    }

    /// `crates/frust-drive/templates/app/ios.tmpl/Runner.xcodeproj/project.pbxproj.tmpl`
    /// before the `Embed Frust bundle` phase was added.
    const OLD_PBXPROJ_TMPL: &str = r##"// !$*UTF8*$!
{
	archiveVersion = 1;
	classes = {
	};
	objectVersion = 54;
	objects = {

/* Begin PBXBuildFile section */
		ABCDABCDABCDABCDABCD0020 /* AppDelegate.swift in Sources */ = {isa = PBXBuildFile; fileRef = ABCDABCDABCDABCDABCD0010 /* AppDelegate.swift */; };
		ABCDABCDABCDABCDABCD0021 /* SceneDelegate.swift in Sources */ = {isa = PBXBuildFile; fileRef = ABCDABCDABCDABCDABCD0011 /* SceneDelegate.swift */; };
		ABCDABCDABCDABCDABCD0027 /* Assets.xcassets in Resources */ = {isa = PBXBuildFile; fileRef = ABCDABCDABCDABCDABCD0017 /* Assets.xcassets */; };
		ABCDABCDABCDABCDABCD0033 /* FrustEmbedding in Frameworks */ = {isa = PBXBuildFile; productRef = ABCDABCDABCDABCDABCD0032 /* FrustEmbedding */; };
/* End PBXBuildFile section */

/* Begin PBXFileReference section */
		ABCDABCDABCDABCDABCD0003 /* Runner.app */ = {isa = PBXFileReference; explicitFileType = wrapper.application; includeInIndex = 0; path = Runner.app; sourceTree = BUILT_PRODUCTS_DIR; };
		ABCDABCDABCDABCDABCD0010 /* AppDelegate.swift */ = {isa = PBXFileReference; lastKnownFileType = sourcecode.swift; path = AppDelegate.swift; sourceTree = "<group>"; };
		ABCDABCDABCDABCDABCD0011 /* SceneDelegate.swift */ = {isa = PBXFileReference; lastKnownFileType = sourcecode.swift; path = SceneDelegate.swift; sourceTree = "<group>"; };
		ABCDABCDABCDABCDABCD0014 /* Info.plist */ = {isa = PBXFileReference; lastKnownFileType = text.plist.xml; path = Info.plist; sourceTree = "<group>"; };
		ABCDABCDABCDABCDABCD0017 /* Assets.xcassets */ = {isa = PBXFileReference; lastKnownFileType = folder.assetcatalog; path = Assets.xcassets; sourceTree = "<group>"; };
/* End PBXFileReference section */

/* Begin PBXFrameworksBuildPhase section */
		ABCDABCDABCDABCDABCD0005 /* Frameworks */ = {
			isa = PBXFrameworksBuildPhase;
			buildActionMask = 2147483647;
			files = (
				ABCDABCDABCDABCDABCD0033 /* FrustEmbedding in Frameworks */,
			);
			runOnlyForDeploymentPostprocessing = 0;
		};
/* End PBXFrameworksBuildPhase section */

/* Begin PBXResourcesBuildPhase section */
		ABCDABCDABCDABCDABCD0030 /* Resources */ = {
			isa = PBXResourcesBuildPhase;
			buildActionMask = 2147483647;
			files = (
				ABCDABCDABCDABCDABCD0027 /* Assets.xcassets in Resources */,
			);
			runOnlyForDeploymentPostprocessing = 0;
		};
/* End PBXResourcesBuildPhase section */

/* Begin PBXGroup section */
		ABCDABCDABCDABCDABCD0007 = {
			isa = PBXGroup;
			children = (
				ABCDABCDABCDABCDABCD0009 /* Runner */,
				ABCDABCDABCDABCDABCD0008 /* Products */,
			);
			sourceTree = "<group>";
		};
		ABCDABCDABCDABCDABCD0008 /* Products */ = {
			isa = PBXGroup;
			children = (
				ABCDABCDABCDABCDABCD0003 /* Runner.app */,
			);
			name = Products;
			sourceTree = "<group>";
		};
		ABCDABCDABCDABCDABCD0009 /* Runner */ = {
			isa = PBXGroup;
			children = (
				ABCDABCDABCDABCDABCD0010 /* AppDelegate.swift */,
				ABCDABCDABCDABCDABCD0011 /* SceneDelegate.swift */,
				ABCDABCDABCDABCDABCD0014 /* Info.plist */,
				ABCDABCDABCDABCDABCD0017 /* Assets.xcassets */,
			);
			path = Runner;
			sourceTree = "<group>";
		};
/* End PBXGroup section */

/* Begin PBXNativeTarget section */
		ABCDABCDABCDABCDABCD0002 /* Runner */ = {
			isa = PBXNativeTarget;
			buildConfigurationList = ABCDABCDABCDABCDABCD000B /* Build configuration list for PBXNativeTarget "Runner" */;
			buildPhases = (
				ABCDABCDABCDABCDABCD0006 /* Build Rust staticlib */,
				ABCDABCDABCDABCDABCD0004 /* Sources */,
				ABCDABCDABCDABCDABCD0005 /* Frameworks */,
				ABCDABCDABCDABCDABCD0030 /* Resources */,
			);
			buildRules = (
			);
			dependencies = (
			);
			name = Runner;
			packageProductDependencies = (
				ABCDABCDABCDABCDABCD0032 /* FrustEmbedding */,
			);
			productName = Runner;
			productReference = ABCDABCDABCDABCDABCD0003 /* Runner.app */;
			productType = "com.apple.product-type.application";
		};
/* End PBXNativeTarget section */

/* Begin PBXProject section */
		ABCDABCDABCDABCDABCD0001 /* Project object */ = {
			isa = PBXProject;
			attributes = {
				BuildIndependentTargetsInParallel = YES;
				LastUpgradeCheck = 1600;
				TargetAttributes = {
					ABCDABCDABCDABCDABCD0002 = {
						CreatedOnToolsVersion = 16.0;
					};
				};
			};
			buildConfigurationList = ABCDABCDABCDABCDABCD000A /* Build configuration list for PBXProject "Runner" */;
			compatibilityVersion = "Xcode 14.0";
			developmentRegion = en;
			hasScannedForEncodings = 0;
			knownRegions = (
				en,
				Base,
			);
			mainGroup = ABCDABCDABCDABCDABCD0007;
			packageReferences = (
				ABCDABCDABCDABCDABCD0031 /* XCLocalSwiftPackageReference "FrustEmbedding" */,
			);
			productRefGroup = ABCDABCDABCDABCDABCD0008 /* Products */;
			projectDirPath = "";
			projectRoot = "";
			targets = (
				ABCDABCDABCDABCDABCD0002 /* Runner */,
			);
		};
/* End PBXProject section */

/* Begin PBXShellScriptBuildPhase section */
		ABCDABCDABCDABCDABCD0006 /* Build Rust staticlib */ = {
			isa = PBXShellScriptBuildPhase;
			alwaysOutOfDate = 1;
			buildActionMask = 2147483647;
			files = (
			);
			inputPaths = (
			);
			name = "Build Rust staticlib";
			outputPaths = (
			);
			runOnlyForDeploymentPostprocessing = 0;
			shellPath = /bin/sh;
			shellScript = "set -e\n# Xcode runs script phases with its own PATH, which lacks rustup's bin dir.\nexport PATH=\"${CARGO_HOME:-$HOME/.cargo}/bin:$PATH\"\ncase \"$PLATFORM_NAME\" in\niphonesimulator)\nif [ \"$ARCHS\" = \"x86_64\" ]; then TRIPLE=\"x86_64-apple-ios\"; else TRIPLE=\"aarch64-apple-ios-sim\"; fi\n;;\n*)\nTRIPLE=\"aarch64-apple-ios\"\n;;\nesac\ncase \"$CONFIGURATION\" in\nRelease*)\nPROFILE_DIR=\"release\"\nCARGO_FLAGS=\"--release\"\n;;\nProfile*)\nPROFILE_DIR=\"profile\"\nCARGO_FLAGS=\"--profile profile\"\n;;\n*)\nPROFILE_DIR=\"debug\"\nCARGO_FLAGS=\"\"\n;;\nesac\nif [ -n \"${FRUST_DEFINES:-}\" ]; then\nfor kv in $(echo \"$FRUST_DEFINES\" | base64 -d | tr ';' ' '); do export \"$kv\"; done\nfi\nCARGO_FEATURES=\"\"\nif [ -n \"${FRUST_FEATURES:-}\" ]; then\nCARGO_FEATURES=\"--features $(echo \"$FRUST_FEATURES\" | base64 -d)\"\nfi\nexport IPHONEOS_DEPLOYMENT_TARGET\ncd \"$SRCROOT/..\"\ncargo build --target \"$TRIPLE\" $CARGO_FLAGS $CARGO_FEATURES\nTARGET_DIR=\"${CARGO_TARGET_DIR:-$(cargo metadata --format-version 1 --no-deps | sed -n 's/.*\"target_directory\":\"\\([^\"]*\\)\".*/\\1/p')}\"\nif [ -z \"$TARGET_DIR\" ]; then\necho \"error: could not resolve cargo target directory\" >&2\nexit 1\nfi\ncp \"$TARGET_DIR/$TRIPLE/$PROFILE_DIR/lib{{ project_name }}.a\" \"$BUILT_PRODUCTS_DIR/\"\n";
		};
/* End PBXShellScriptBuildPhase section */

/* Begin PBXSourcesBuildPhase section */
		ABCDABCDABCDABCDABCD0004 /* Sources */ = {
			isa = PBXSourcesBuildPhase;
			buildActionMask = 2147483647;
			files = (
				ABCDABCDABCDABCDABCD0020 /* AppDelegate.swift in Sources */,
				ABCDABCDABCDABCDABCD0021 /* SceneDelegate.swift in Sources */,
			);
			runOnlyForDeploymentPostprocessing = 0;
		};
/* End PBXSourcesBuildPhase section */

/* Begin XCBuildConfiguration section */
		ABCDABCDABCDABCDABCD000C /* Debug */ = {
			isa = XCBuildConfiguration;
			buildSettings = {
				ALWAYS_SEARCH_USER_PATHS = NO;
				CLANG_ENABLE_MODULES = YES;
				CLANG_ENABLE_OBJC_ARC = YES;
				COPY_PHASE_STRIP = NO;
				CURRENT_PROJECT_VERSION = 1;
				DEBUG_INFORMATION_FORMAT = dwarf;
				ENABLE_STRICT_OBJC_MSGSEND = YES;
				ENABLE_TESTABILITY = YES;
				ENABLE_USER_SCRIPT_SANDBOXING = NO;
				GCC_OPTIMIZATION_LEVEL = 0;
				IPHONEOS_DEPLOYMENT_TARGET = 15.1;
				MARKETING_VERSION = 1.0;
				ONLY_ACTIVE_ARCH = YES;
				SDKROOT = iphoneos;
				SWIFT_ACTIVE_COMPILATION_CONDITIONS = DEBUG;
				SWIFT_OPTIMIZATION_LEVEL = "-Onone";
				SWIFT_VERSION = 5.0;
			};
			name = Debug;
		};
		ABCDABCDABCDABCDABCD000D /* Release */ = {
			isa = XCBuildConfiguration;
			buildSettings = {
				ALWAYS_SEARCH_USER_PATHS = NO;
				CLANG_ENABLE_MODULES = YES;
				CLANG_ENABLE_OBJC_ARC = YES;
				COPY_PHASE_STRIP = NO;
				CURRENT_PROJECT_VERSION = 1;
				DEBUG_INFORMATION_FORMAT = "dwarf-with-dsym";
				ENABLE_NS_ASSERTIONS = NO;
				ENABLE_STRICT_OBJC_MSGSEND = YES;
				ENABLE_USER_SCRIPT_SANDBOXING = NO;
				IPHONEOS_DEPLOYMENT_TARGET = 15.1;
				MARKETING_VERSION = 1.0;
				SDKROOT = iphoneos;
				SWIFT_COMPILATION_MODE = wholemodule;
				SWIFT_OPTIMIZATION_LEVEL = "-O";
				SWIFT_VERSION = 5.0;
				VALIDATE_PRODUCT = YES;
			};
			name = Release;
		};
		ABCDABCDABCDABCDABCD0025 /* Profile */ = {
			isa = XCBuildConfiguration;
			buildSettings = {
				ALWAYS_SEARCH_USER_PATHS = NO;
				CLANG_ENABLE_MODULES = YES;
				CLANG_ENABLE_OBJC_ARC = YES;
				COPY_PHASE_STRIP = NO;
				CURRENT_PROJECT_VERSION = 1;
				DEBUG_INFORMATION_FORMAT = "dwarf-with-dsym";
				ENABLE_NS_ASSERTIONS = NO;
				ENABLE_STRICT_OBJC_MSGSEND = YES;
				ENABLE_USER_SCRIPT_SANDBOXING = NO;
				IPHONEOS_DEPLOYMENT_TARGET = 15.1;
				MARKETING_VERSION = 1.0;
				SDKROOT = iphoneos;
				SWIFT_COMPILATION_MODE = wholemodule;
				SWIFT_OPTIMIZATION_LEVEL = "-O";
				SWIFT_VERSION = 5.0;
				VALIDATE_PRODUCT = YES;
			};
			name = Profile;
		};
		ABCDABCDABCDABCDABCD000E /* Debug */ = {
			isa = XCBuildConfiguration;
			buildSettings = {
				ASSETCATALOG_COMPILER_APPICON_NAME = AppIcon;
				CODE_SIGNING_ALLOWED = NO;
				CODE_SIGNING_REQUIRED = NO;
				CODE_SIGN_STYLE = Automatic;
				FRUST_DEFINES = "";
				FRUST_FEATURES = "";
				GENERATE_INFOPLIST_FILE = NO;
				INFOPLIST_FILE = Runner/Info.plist;
				LD_RUNPATH_SEARCH_PATHS = (
					"$(inherited)",
					"@executable_path/Frameworks",
				);
				LIBRARY_SEARCH_PATHS = "$(inherited) $(BUILT_PRODUCTS_DIR)";
				OTHER_LDFLAGS = (
					"-l{{ project_name }}",
					"-framework",
					Metal,
					"-framework",
					QuartzCore,
					"-framework",
					CoreText,
					"-framework",
					CoreGraphics,
					"-framework",
					CoreFoundation,
					"-framework",
					UIKit,
				);
				FRUST_DISPLAY_NAME = "{{ title_case_name }}";
				PRODUCT_BUNDLE_IDENTIFIER = "{{ iosIdentifier }}";
				PRODUCT_NAME = "$(TARGET_NAME)";
				SWIFT_VERSION = 5.0;
				TARGETED_DEVICE_FAMILY = "1,2";
			};
			name = Debug;
		};
		ABCDABCDABCDABCDABCD000F /* Release */ = {
			isa = XCBuildConfiguration;
			buildSettings = {
				ASSETCATALOG_COMPILER_APPICON_NAME = AppIcon;
				CODE_SIGNING_ALLOWED = NO;
				CODE_SIGNING_REQUIRED = NO;
				CODE_SIGN_STYLE = Automatic;
				FRUST_DEFINES = "";
				FRUST_FEATURES = "";
				GENERATE_INFOPLIST_FILE = NO;
				INFOPLIST_FILE = Runner/Info.plist;
				LD_RUNPATH_SEARCH_PATHS = (
					"$(inherited)",
					"@executable_path/Frameworks",
				);
				LIBRARY_SEARCH_PATHS = "$(inherited) $(BUILT_PRODUCTS_DIR)";
				OTHER_LDFLAGS = (
					"-l{{ project_name }}",
					"-framework",
					Metal,
					"-framework",
					QuartzCore,
					"-framework",
					CoreText,
					"-framework",
					CoreGraphics,
					"-framework",
					CoreFoundation,
					"-framework",
					UIKit,
				);
				FRUST_DISPLAY_NAME = "{{ title_case_name }}";
				PRODUCT_BUNDLE_IDENTIFIER = "{{ iosIdentifier }}";
				PRODUCT_NAME = "$(TARGET_NAME)";
				SWIFT_VERSION = 5.0;
				TARGETED_DEVICE_FAMILY = "1,2";
			};
			name = Release;
		};
		ABCDABCDABCDABCDABCD0026 /* Profile */ = {
			isa = XCBuildConfiguration;
			buildSettings = {
				ASSETCATALOG_COMPILER_APPICON_NAME = AppIcon;
				CODE_SIGNING_ALLOWED = NO;
				CODE_SIGNING_REQUIRED = NO;
				CODE_SIGN_STYLE = Automatic;
				FRUST_DEFINES = "";
				FRUST_FEATURES = "";
				FRUST_PROFILE = 1;
				GENERATE_INFOPLIST_FILE = NO;
				INFOPLIST_FILE = Runner/Info.plist;
				LD_RUNPATH_SEARCH_PATHS = (
					"$(inherited)",
					"@executable_path/Frameworks",
				);
				LIBRARY_SEARCH_PATHS = "$(inherited) $(BUILT_PRODUCTS_DIR)";
				OTHER_LDFLAGS = (
					"-l{{ project_name }}",
					"-framework",
					Metal,
					"-framework",
					QuartzCore,
					"-framework",
					CoreText,
					"-framework",
					CoreGraphics,
					"-framework",
					CoreFoundation,
					"-framework",
					UIKit,
				);
				FRUST_DISPLAY_NAME = "{{ title_case_name }}";
				PRODUCT_BUNDLE_IDENTIFIER = "{{ iosIdentifier }}";
				PRODUCT_NAME = "$(TARGET_NAME)";
				SWIFT_VERSION = 5.0;
				TARGETED_DEVICE_FAMILY = "1,2";
			};
			name = Profile;
		};
/* End XCBuildConfiguration section */

/* Begin XCConfigurationList section */
		ABCDABCDABCDABCDABCD000A /* Build configuration list for PBXProject "Runner" */ = {
			isa = XCConfigurationList;
			buildConfigurations = (
				ABCDABCDABCDABCDABCD000C /* Debug */,
				ABCDABCDABCDABCDABCD000D /* Release */,
				ABCDABCDABCDABCDABCD0025 /* Profile */,
			);
			defaultConfigurationIsVisible = 0;
			defaultConfigurationName = Release;
		};
		ABCDABCDABCDABCDABCD000B /* Build configuration list for PBXNativeTarget "Runner" */ = {
			isa = XCConfigurationList;
			buildConfigurations = (
				ABCDABCDABCDABCDABCD000E /* Debug */,
				ABCDABCDABCDABCDABCD000F /* Release */,
				ABCDABCDABCDABCDABCD0026 /* Profile */,
			);
			defaultConfigurationIsVisible = 0;
			defaultConfigurationName = Release;
		};
/* End XCConfigurationList section */

/* Begin XCLocalSwiftPackageReference section */
		ABCDABCDABCDABCDABCD0031 /* XCLocalSwiftPackageReference "FrustEmbedding" */ = {
			isa = XCLocalSwiftPackageReference;
			relativePath = "FrustEmbedding";
		};
/* End XCLocalSwiftPackageReference section */

/* Begin XCSwiftPackageProductDependency section */
		ABCDABCDABCDABCDABCD0032 /* FrustEmbedding */ = {
			isa = XCSwiftPackageProductDependency;
			productName = FrustEmbedding;
		};
/* End XCSwiftPackageProductDependency section */
	};
	rootObject = ABCDABCDABCDABCDABCD0001 /* Project object */;
}
"##;
}

#[cfg(test)]
mod android_tests {
    use super::*;
    use crate::scaffold::{self, TemplateContext};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn temp_dir(tag: &str) -> PathBuf {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "frust-drive-android-wiring-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// `android/app/build.gradle.kts` as `frust create` renders it today.
    fn fresh_script() -> String {
        let dest = temp_dir("fresh-scaffold").join("app");
        let ctx = TemplateContext {
            project_name: "my_app".into(),
            title_case_name: "My App".into(),
            org: "dev.f0x".into(),
            description: "A new Frust application.".into(),
            frust_version: "0.1.0".into(),
            frust: scaffold::FrustDependency::Path("/nonexistent/frust".into()),
            deeplink_scheme: None,
            deeplink_host: None,
        };
        scaffold::generate(&dest, &ctx, None, false, None).unwrap();
        let text = fs::read_to_string(dest.join(APP_BUILD_GRADLE_REL)).unwrap();
        let _ = fs::remove_dir_all(dest.parent().unwrap());
        text
    }

    /// The fresh script without the lines of `statements`: a script
    /// scaffolded before they existed.
    fn script_without(statements: &[&str]) -> String {
        let mut text = fresh_script();
        for statement in statements {
            let lines = android_gradle_lines(statement);
            assert!(text.contains(&lines), "{statement}");
            text = text.replacen(&lines, "", 1);
            assert!(!has_statement(&text, statement));
        }
        text
    }

    fn project_with(tag: &str, script: &str) -> PathBuf {
        let dir = temp_dir(tag);
        let path = dir.join(APP_BUILD_GRADLE_REL);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, script).unwrap();
        dir
    }

    fn read_script(dir: &Path) -> String {
        fs::read_to_string(dir.join(APP_BUILD_GRADLE_REL)).unwrap()
    }

    #[test]
    fn a_new_project_has_the_assets_lines_after_the_jni_libs_line() {
        let fresh = fresh_script();
        for statement in ANDROID_ASSETS_STATEMENTS {
            assert!(has_statement(&fresh, statement), "{statement}");
        }
        let jni_line = fresh
            .lines()
            .find(|line| line.trim_start().starts_with(JNI_LIBS_PREFIX))
            .unwrap();
        let block: String = ANDROID_ASSETS_STATEMENTS
            .iter()
            .map(|statement| android_gradle_lines(statement))
            .collect();
        assert!(fresh.contains(&format!("{jni_line}\n{block}")), "{fresh}");
        let dir = project_with("fresh", &fresh);
        assert_eq!(
            ensure_android_assets_dir(&dir).unwrap(),
            WiringOutcome::AlreadyPresent
        );
        assert_eq!(read_script(&dir), fresh);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_old_script_gains_the_template_lines_once() {
        let old = script_without(&ANDROID_ASSETS_STATEMENTS);
        let dir = project_with("old", &old);
        assert_eq!(
            ensure_android_assets_dir(&dir).unwrap(),
            WiringOutcome::Applied
        );
        let wired = read_script(&dir);
        assert_eq!(wired, fresh_script(), "only the template lines were added");
        assert_eq!(
            ensure_android_assets_dir(&dir).unwrap(),
            WiringOutcome::AlreadyPresent
        );
        assert_eq!(read_script(&dir), wired);
        let _ = fs::remove_dir_all(&dir);
    }

    /// A script holding one of the statements gains the other, in template
    /// order: the result is the fresh script.
    #[test]
    fn a_script_with_one_statement_gains_the_other_in_template_order() {
        for present in ANDROID_ASSETS_STATEMENTS {
            let missing: Vec<&str> = ANDROID_ASSETS_STATEMENTS
                .into_iter()
                .filter(|statement| *statement != present)
                .collect();
            let partial = script_without(&missing);
            let dir = project_with("partial", &partial);
            assert_eq!(
                ensure_android_assets_dir(&dir).unwrap(),
                WiringOutcome::Applied
            );
            assert_eq!(read_script(&dir), fresh_script(), "{present}");
            let _ = fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn an_unrecognisable_script_is_refused_and_unchanged() {
        let old = script_without(&ANDROID_ASSETS_STATEMENTS);
        let cases = [
            ("no-jni-line", old.replace(JNI_LIBS_PREFIX, "// moved")),
            ("empty", String::new()),
            (
                "other",
                "plugins { id(\"com.android.application\") }\n".into(),
            ),
        ];
        for (tag, text) in cases {
            let dir = project_with(tag, &text);
            let err = ensure_android_assets_dir(&dir)
                .err()
                .unwrap_or_else(|| panic!("{tag} was accepted"));
            assert!(
                matches!(err, WiringError::GradleUnrecognised { .. }),
                "{tag}: {err}"
            );
            let message = err.to_string();
            assert!(message.contains(MIGRATION_DOC), "{message}");
            assert!(message.contains(APP_BUILD_GRADLE_REL), "{message}");
            assert_eq!(read_script(&dir), text, "{tag}");
            let _ = fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn a_commented_out_statement_does_not_count() {
        let old = script_without(&ANDROID_ASSETS_STATEMENTS);
        let commented = old.replacen(
            "    sourceSets.getByName(\"main\").jniLibs",
            &format!(
                "    // {ANDROID_ASSETS_STATEMENT}\n    sourceSets.getByName(\"main\").jniLibs"
            ),
            1,
        );
        assert!(!has_statement(&commented, ANDROID_ASSETS_STATEMENT));
        let dir = project_with("commented", &commented);
        assert_eq!(
            ensure_android_assets_dir(&dir).unwrap(),
            WiringOutcome::Applied
        );
        assert!(has_statement(&read_script(&dir), ANDROID_ASSETS_STATEMENT));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_android_project_is_reported() {
        let dir = temp_dir("no-android");
        assert_eq!(
            ensure_android_assets_dir(&dir).unwrap(),
            WiringOutcome::NoAndroidProject
        );
        assert!(!dir.join("android").exists());
        let _ = fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod hooks_tests {
    use super::*;
    use crate::process::FakeProcessRunner;
    use crate::scaffold::{self, TemplateContext};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    const ASSETS: &str = "\n[assets]\ninclude = [\"notes.txt\"]\n";
    const LIBRARY: &str = "\n[[native-library]]\nname = \"probe\"\npackage = \"probe\"\n";
    const GRADLE_LINE: &str = "Added the assets source directory to android/app/build.gradle.kts";
    const PHASE_LINE: &str =
        "Added the `Embed Frust bundle` build phase to ios/Runner.xcodeproj/project.pbxproj";

    /// An app scaffolded before the assets lines and the embed phase existed,
    /// with `extra` appended to its `frust.toml`. It has no `Cargo.toml`, so
    /// its libraries are its own and no dependency graph is read.
    fn old_app(tag: &str, extra: &str) -> PathBuf {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "frust-drive-project-hooks-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let dir = root.join("app");
        let ctx = TemplateContext {
            project_name: "my_app".into(),
            title_case_name: "My App".into(),
            org: "dev.f0x".into(),
            description: "A new Frust application.".into(),
            frust_version: "0.1.0".into(),
            frust: scaffold::FrustDependency::Path("/nonexistent/frust".into()),
            deeplink_scheme: None,
            deeplink_host: None,
        };
        scaffold::generate(&dir, &ctx, None, false, None).unwrap();
        fs::remove_file(dir.join("Cargo.toml")).unwrap();

        let gradle = dir.join(APP_BUILD_GRADLE_REL);
        let mut script = fs::read_to_string(&gradle).unwrap();
        for statement in ANDROID_ASSETS_STATEMENTS {
            script = script.replacen(&android_gradle_lines(statement), "", 1);
            assert!(!has_statement(&script, statement), "{statement}");
        }
        fs::write(&gradle, script).unwrap();

        let pbxproj = dir.join(PBXPROJ_REL);
        let id = EMBED_PHASE_ID;
        let old = fs::read_to_string(&pbxproj)
            .unwrap()
            .replace(&embed_phase_block(id), "")
            .replace(&embed_phase_entry("\t\t\t", id), "");
        assert!(!old.contains(id));
        fs::write(&pbxproj, old).unwrap();

        let toml = dir.join("frust.toml");
        let text = fs::read_to_string(&toml).unwrap() + extra;
        fs::write(&toml, text).unwrap();
        dir
    }

    fn hooks(dir: &Path, platform: Platform) -> anyhow::Result<Vec<String>> {
        let runner = FakeProcessRunner::new();
        let cargo = crate::packages::CargoLocator::new(&runner);
        let mut lines = Vec::new();
        ensure_project_hooks(dir, platform, &cargo, &mut |l| lines.push(l.to_string()))?;
        Ok(lines)
    }

    fn read(dir: &Path, rel: &str) -> Vec<u8> {
        fs::read(dir.join(rel)).unwrap()
    }

    fn cleanup(dir: &Path) {
        let _ = fs::remove_dir_all(dir.parent().unwrap());
    }

    /// Android, assets declared, lines absent: the lines are added with one
    /// line reported, and the Xcode project is not touched.
    #[test]
    fn android_with_assets_adds_the_gradle_lines_once() {
        let dir = old_app("android-assets", ASSETS);
        let pbxproj = read(&dir, PBXPROJ_REL);
        let lines = hooks(&dir, Platform::Android).unwrap();
        assert_eq!(lines, vec![GRADLE_LINE.to_string()]);
        let script = String::from_utf8(read(&dir, APP_BUILD_GRADLE_REL)).unwrap();
        for statement in ANDROID_ASSETS_STATEMENTS {
            assert!(has_statement(&script, statement), "{statement}");
        }
        assert_eq!(read(&dir, PBXPROJ_REL), pbxproj);
        cleanup(&dir);
    }

    /// Android, the lines already present: nothing is written or reported.
    #[test]
    fn android_with_the_lines_present_writes_nothing() {
        let dir = old_app("android-present", ASSETS);
        hooks(&dir, Platform::Android).unwrap();
        let wired = read(&dir, APP_BUILD_GRADLE_REL);
        let lines = hooks(&dir, Platform::Android).unwrap();
        assert!(lines.is_empty(), "{lines:?}");
        assert_eq!(read(&dir, APP_BUILD_GRADLE_REL), wired);
        cleanup(&dir);
    }

    /// No assets declared (none, or an empty `include`): nothing is written
    /// on Android, even with a library declared.
    #[test]
    fn android_without_assets_writes_nothing() {
        for extra in ["", "\n[assets]\ninclude = []\n", LIBRARY] {
            let dir = old_app("android-none", extra);
            let gradle = read(&dir, APP_BUILD_GRADLE_REL);
            let pbxproj = read(&dir, PBXPROJ_REL);
            let lines = hooks(&dir, Platform::Android).unwrap();
            assert!(lines.is_empty(), "{extra:?}: {lines:?}");
            assert_eq!(read(&dir, APP_BUILD_GRADLE_REL), gradle, "{extra:?}");
            assert_eq!(read(&dir, PBXPROJ_REL), pbxproj, "{extra:?}");
            cleanup(&dir);
        }
    }

    /// iOS, a library declared and the phase absent: the phase is added with
    /// one line reported, and the Gradle script is not touched.
    #[test]
    fn ios_with_a_library_adds_the_embed_phase() {
        let dir = old_app("ios-library", LIBRARY);
        let gradle = read(&dir, APP_BUILD_GRADLE_REL);
        let lines = hooks(&dir, Platform::Ios).unwrap();
        assert_eq!(lines, vec![PHASE_LINE.to_string()]);
        let wired = String::from_utf8(read(&dir, PBXPROJ_REL)).unwrap();
        assert!(wired.contains(&embed_phase_block(EMBED_PHASE_ID)));
        assert_eq!(read(&dir, APP_BUILD_GRADLE_REL), gradle);
        let lines = hooks(&dir, Platform::Ios).unwrap();
        assert!(lines.is_empty(), "{lines:?}");
        cleanup(&dir);
    }

    /// iOS, assets alone: the phase is added; declaring nothing leaves the
    /// project alone.
    #[test]
    fn ios_with_assets_adds_the_phase_and_nothing_declared_adds_nothing() {
        let dir = old_app("ios-assets", ASSETS);
        assert_eq!(
            hooks(&dir, Platform::Ios).unwrap(),
            vec![PHASE_LINE.to_string()]
        );
        cleanup(&dir);

        let dir = old_app("ios-none", "");
        let pbxproj = read(&dir, PBXPROJ_REL);
        assert!(hooks(&dir, Platform::Ios).unwrap().is_empty());
        assert_eq!(read(&dir, PBXPROJ_REL), pbxproj);
        cleanup(&dir);
    }

    /// A project file the edit cannot parse is an error naming the
    /// migration document, and the file stays unchanged.
    #[test]
    fn an_unparsable_project_file_is_an_error_naming_the_recipe() {
        let dir = old_app("unparsable", ASSETS);
        fs::write(dir.join(APP_BUILD_GRADLE_REL), "not a gradle script").unwrap();
        let err = hooks(&dir, Platform::Android).unwrap_err();
        assert!(format!("{err:#}").contains(MIGRATION_DOC), "{err:#}");
        assert_eq!(read(&dir, APP_BUILD_GRADLE_REL), b"not a gradle script");
        cleanup(&dir);
    }

    /// An app without a `frust.toml` is left alone on both lanes.
    #[test]
    fn no_manifest_is_left_alone() {
        let dir = old_app("no-manifest", ASSETS);
        fs::remove_file(dir.join("frust.toml")).unwrap();
        for platform in [Platform::Android, Platform::Ios] {
            assert!(hooks(&dir, platform).unwrap().is_empty(), "{platform:?}");
        }
        cleanup(&dir);
    }
}
