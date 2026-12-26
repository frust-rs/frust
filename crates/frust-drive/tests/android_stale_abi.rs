//! The native libraries staged for Gradle are exactly the ABIs a build
//! targets. Gradle packages the whole `build/android/jniLibs` directory, so an
//! ABI directory an earlier build left there for another target would ship in
//! this one's APK.
//!
//! No Gradle or NDK runs here: each test lays the staging directory out by
//! hand, as `cargo ndk -o` does, and calls the step both Android lanes run
//! before Gradle.

use frust_drive::android_build::retain_staged_abis;
use frust_drive::build_dirs::BuildLayout;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

fn project(tag: &str) -> PathBuf {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "frust-drive-android-stale-abi-{tag}-{}-{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Stages an app library and a declared native library for `abi`.
fn stage(project: &Path, abi: &str) {
    let dir = project.join(BuildLayout::android_jni_libs()).join(abi);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("libapp.so"), abi).unwrap();
    fs::write(dir.join("libprobe.so"), abi).unwrap();
}

/// The names in the staging directory, sorted.
fn staged(project: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(project.join(BuildLayout::android_jni_libs()))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn retain(project: &Path, abis: &[&str]) -> Vec<String> {
    let mut lines = Vec::new();
    retain_staged_abis(project, abis, &mut |line| lines.push(line.to_string())).unwrap();
    lines
}

/// An x86_64 emulator build followed by an arm64 release build: the x86_64
/// directory is gone, and the arm64 one keeps every library it had.
#[test]
fn a_stale_abi_does_not_survive_a_build_for_another_abi() {
    let project = project("other-abi");
    stage(&project, "x86_64");
    stage(&project, "arm64-v8a");

    let lines = retain(&project, &["arm64-v8a"]);

    assert_eq!(staged(&project), ["arm64-v8a"]);
    let kept = project
        .join(BuildLayout::android_jni_libs())
        .join("arm64-v8a");
    assert!(kept.join("libapp.so").is_file());
    assert!(kept.join("libprobe.so").is_file());
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].ends_with(": x86_64"), "{lines:?}");

    assert!(
        retain(&project, &["arm64-v8a"]).is_empty(),
        "nothing left to remove, nothing to say"
    );
    let _ = fs::remove_dir_all(&project);
}

/// A build for several ABIs (split per ABI, or an App Bundle) keeps each of
/// them and drops only the rest.
#[test]
fn every_targeted_abi_is_kept() {
    let project = project("multi-abi");
    for abi in ["arm64-v8a", "armeabi-v7a", "x86_64"] {
        stage(&project, abi);
    }
    assert!(retain(&project, &["arm64-v8a", "armeabi-v7a", "x86_64"]).is_empty());
    assert_eq!(staged(&project), ["arm64-v8a", "armeabi-v7a", "x86_64"]);

    retain(&project, &["arm64-v8a", "x86_64"]);
    assert_eq!(staged(&project), ["arm64-v8a", "x86_64"]);
    let _ = fs::remove_dir_all(&project);
}

/// Only directories named as an Android ABI are removed, `x86` included;
/// anything else in the staging directory stays.
#[test]
fn only_abi_named_directories_are_removed() {
    let project = project("other-names");
    for name in [
        "arm64-v8a",
        "armeabi",
        "riscv64",
        "x86",
        "x86_64",
        "notes",
        "x86_64-backup",
    ] {
        stage(&project, name);
    }
    let lines = retain(&project, &["arm64-v8a"]);
    assert_eq!(staged(&project), ["arm64-v8a", "notes", "x86_64-backup"]);
    assert!(
        lines[0].ends_with(": armeabi, riscv64, x86, x86_64"),
        "{lines:?}"
    );
    let _ = fs::remove_dir_all(&project);
}

/// The first build of a project has no staging directory yet; none is made.
#[test]
fn a_project_without_a_staging_directory_is_left_alone() {
    let project = project("fresh");
    assert!(retain(&project, &["arm64-v8a"]).is_empty());
    assert!(!project.join(BuildLayout::android_jni_libs()).exists());
    let _ = fs::remove_dir_all(&project);
}

/// A symlinked ABI directory is unlinked without touching what it points at,
/// and a staging directory linked out of the project is not touched, which one
/// line says.
#[cfg(unix)]
#[test]
fn symlinks_are_never_followed_out_of_the_project() {
    use std::os::unix::fs::symlink;
    let outside = project("outside");
    stage(&outside, "x86_64");
    let libraries = outside.join(BuildLayout::android_jni_libs());

    let linked_abi = project("linked-abi");
    stage(&linked_abi, "arm64-v8a");
    symlink(
        libraries.join("x86_64"),
        linked_abi
            .join(BuildLayout::android_jni_libs())
            .join("x86_64"),
    )
    .unwrap();
    retain(&linked_abi, &["arm64-v8a"]);
    assert_eq!(staged(&linked_abi), ["arm64-v8a"]);
    assert!(libraries.join("x86_64/libapp.so").is_file());

    let linked_root = project("linked-root");
    fs::create_dir_all(linked_root.join(BuildLayout::android_root())).unwrap();
    symlink(
        &libraries,
        linked_root.join(BuildLayout::android_jni_libs()),
    )
    .unwrap();
    let lines = retain(&linked_root, &["arm64-v8a"]);
    assert_eq!(lines.len(), 1, "{lines:?}");
    let named = linked_root.join(BuildLayout::android_jni_libs());
    assert!(
        lines[0].contains(&named.display().to_string()) && lines[0].contains("were not removed"),
        "{lines:?}"
    );
    assert!(libraries.join("x86_64/libapp.so").is_file());

    for dir in [outside, linked_abi, linked_root] {
        let _ = fs::remove_dir_all(dir);
    }
}
