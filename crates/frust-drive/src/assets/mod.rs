//! Declared app assets (`[assets]` in `frust.toml`): [`collect`] expands the
//! declaration into a sorted [`AssetSet`], [`stage`] writes it into the
//! `frust_assets` directory layout every platform ships, and [`unstage`]
//! removes that directory again.
//!
//! The staged directory holds exactly `manifest.txt` (see [`manifest_file`])
//! and `files/<key>` for every asset. The stamp is a 64-bit prefix of a
//! SHA-256 (the `sha2` dependency this crate already has) over every key,
//! size and content in key order.

pub mod manifest_file;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use sha2::{Digest, Sha256};

use crate::manifest::Manifest;
use crate::native_libs::project_relative;
use manifest_file::{ManifestEntry, ManifestFile, is_valid_key};

/// The staged manifest's file name.
pub const MANIFEST_NAME: &str = "manifest.txt";
/// The staged directory holding the asset files.
pub const FILES_DIR_NAME: &str = "files";

/// One asset file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetEntry {
    /// Project-relative path with forward slashes.
    pub key: String,
    /// The file on disk.
    pub source: PathBuf,
    /// Size in bytes.
    pub size: u64,
}

/// The expanded `[assets]` declaration.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AssetSet {
    /// The assets, sorted by key.
    pub entries: Vec<AssetEntry>,
    /// Hidden files and directories skipped inside included directories.
    pub skipped_hidden: usize,
}

impl AssetSet {
    /// Whether nothing is declared; callers then stage nothing.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// The result of [`stage`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedAssets {
    /// The 16-hex-digit stamp written to the manifest.
    pub stamp: String,
    /// Number of assets staged.
    pub file_count: usize,
    /// Files actually copied by this call (the rest were already current).
    pub copied: usize,
}

/// Why assets could not be collected or staged.
#[derive(Debug, thiserror::Error)]
pub enum AssetError {
    /// A declared path breaks the project-relative path rules.
    #[error("`[assets] include` path `{path}` {reason}")]
    UnsafePath {
        /// The path as written.
        path: String,
        /// The rule it breaks.
        reason: &'static str,
    },
    /// A declared file or directory does not exist.
    #[error("`[assets] include` path `{0}` does not exist")]
    Missing(String),
    /// A path without a trailing `/` names a directory.
    #[error("`[assets] include` path `{0}` is a directory; end it with `/`")]
    DirectoryNotMarked(String),
    /// A path with a trailing `/` names a file.
    #[error("`[assets] include` path `{0}` ends with `/` but is a file")]
    FileMarkedAsDirectory(String),
    /// The same key is reached by two entries.
    #[error("asset `{0}` is included more than once")]
    Duplicate(String),
    /// A file name is not valid UTF-8.
    #[error("asset path `{}` is not valid UTF-8", .0.display())]
    NonUtf8(PathBuf),
    /// A file name holds a backslash or a control character.
    #[error("asset path `{}` contains a backslash or control character", .0.display())]
    ForbiddenCharacter(PathBuf),
    /// A declaration names the project root, which has no asset key.
    #[error("`[assets] include` path `{0}` names the project root; name a subdirectory instead")]
    ProjectRoot(String),
    /// A declared path has a dot-named component.
    #[error(
        "`[assets] include` path `{0}` has a dot-named component; hidden files and directories are not assets"
    )]
    HiddenPath(String),
    /// A key breaks the asset key rule the run-time reader applies.
    #[error("asset key `{0}` is not a valid asset key")]
    InvalidKey(String),
    /// A symlink resolves outside the project.
    #[error("asset `{}` is a symlink pointing outside the project", .0.display())]
    SymlinkOutsideProject(PathBuf),
    /// An I/O failure on a named path.
    #[error("asset I/O error on `{}`: {source}", path.display())]
    Io {
        /// The path being read or written.
        path: PathBuf,
        /// The underlying error.
        source: std::io::Error,
    },
}

fn io_err(path: &Path) -> impl FnOnce(std::io::Error) -> AssetError + '_ {
    move |source| AssetError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// Expands `manifest`'s `[assets] include` into a sorted set. A missing
/// section or an empty list yields an empty set.
pub fn collect(project_dir: &Path, manifest: &Manifest) -> Result<AssetSet, AssetError> {
    let mut set = AssetSet::default();
    let Some(section) = &manifest.assets else {
        return Ok(set);
    };
    let root = project_dir.canonicalize().map_err(io_err(project_dir))?;
    let mut by_key: BTreeMap<String, AssetEntry> = BTreeMap::new();
    for declared in &section.include {
        let resolved =
            project_relative(project_dir, declared).map_err(|reason| AssetError::UnsafePath {
                path: declared.clone(),
                reason,
            })?;
        let hidden = Path::new(declared).components().any(|c| {
            matches!(c, Component::Normal(name) if name.to_str().is_some_and(|n| n.starts_with('.')))
        });
        if hidden {
            return Err(AssetError::HiddenPath(declared.clone()));
        }
        let is_dir_decl = declared.ends_with('/');
        let resolved = if is_dir_decl {
            resolved.components().collect::<PathBuf>()
        } else {
            resolved
        };
        let meta = match fs::metadata(&resolved) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(AssetError::Missing(declared.clone()));
            }
            Err(e) => return Err(io_err(&resolved)(e)),
        };
        check_inside(&root, &resolved)?;
        let key = key_of(Path::new(declared))?;
        if key.is_empty() {
            return Err(AssetError::ProjectRoot(declared.clone()));
        }
        if !is_valid_key(&key) {
            return Err(AssetError::InvalidKey(key));
        }
        if is_dir_decl {
            if !meta.is_dir() {
                return Err(AssetError::FileMarkedAsDirectory(declared.clone()));
            }
            let mut ancestors = vec![fs::canonicalize(&resolved).map_err(io_err(&resolved))?];
            walk(
                &root,
                &resolved,
                &key,
                &mut ancestors,
                &mut by_key,
                &mut set.skipped_hidden,
            )?;
        } else {
            if meta.is_dir() {
                return Err(AssetError::DirectoryNotMarked(declared.clone()));
            }
            insert(&mut by_key, key, resolved, meta.len())?;
        }
    }
    set.entries = by_key.into_values().collect();
    Ok(set)
}

fn insert(
    by_key: &mut BTreeMap<String, AssetEntry>,
    key: String,
    source: PathBuf,
    size: u64,
) -> Result<(), AssetError> {
    if by_key.contains_key(&key) {
        return Err(AssetError::Duplicate(key));
    }
    by_key.insert(key.clone(), AssetEntry { key, source, size });
    Ok(())
}

/// The forward-slash key of a relative path, refusing non-UTF-8. Current-
/// directory components are dropped, so `./assets/` has the key `assets`.
fn key_of(relative: &Path) -> Result<String, AssetError> {
    let mut parts = Vec::new();
    for component in relative.components() {
        if let Component::Normal(name) = component {
            let name = name
                .to_str()
                .ok_or_else(|| AssetError::NonUtf8(relative.to_path_buf()))?;
            parts.push(name);
        }
    }
    Ok(parts.join("/"))
}

fn check_inside(root: &Path, path: &Path) -> Result<(), AssetError> {
    let canonical = fs::canonicalize(path).map_err(io_err(path))?;
    if canonical.starts_with(root) {
        Ok(())
    } else {
        Err(AssetError::SymlinkOutsideProject(path.to_path_buf()))
    }
}

fn walk(
    root: &Path,
    dir: &Path,
    key_prefix: &str,
    ancestors: &mut Vec<PathBuf>,
    by_key: &mut BTreeMap<String, AssetEntry>,
    skipped_hidden: &mut usize,
) -> Result<(), AssetError> {
    let mut children: Vec<_> = fs::read_dir(dir)
        .map_err(io_err(dir))?
        .collect::<Result<_, _>>()
        .map_err(io_err(dir))?;
    children.sort_by_key(|child| child.file_name());
    for child in children {
        let name = child.file_name();
        let path = child.path();
        let name_str = name
            .to_str()
            .ok_or_else(|| AssetError::NonUtf8(path.clone()))?;
        if name_str.starts_with('.') {
            *skipped_hidden += 1;
            continue;
        }
        if name_str.contains('\\') || name_str.chars().any(char::is_control) {
            return Err(AssetError::ForbiddenCharacter(path));
        }
        check_inside(root, &path)?;
        let meta = fs::metadata(&path).map_err(io_err(&path))?;
        let key = format!("{key_prefix}/{name_str}");
        if !is_valid_key(&key) {
            return Err(AssetError::InvalidKey(key));
        }
        if meta.is_dir() {
            let canonical = fs::canonicalize(&path).map_err(io_err(&path))?;
            // A symlink back to an ancestor would recurse forever.
            if ancestors.contains(&canonical) {
                continue;
            }
            ancestors.push(canonical);
            walk(root, &path, &key, ancestors, by_key, skipped_hidden)?;
            ancestors.pop();
        } else if meta.is_file() {
            insert(by_key, key, path, meta.len())?;
        }
    }
    Ok(())
}

fn stamp_of(set: &AssetSet) -> Result<String, AssetError> {
    let mut hasher = Sha256::new();
    for entry in &set.entries {
        hasher.update((entry.key.len() as u64).to_le_bytes());
        hasher.update(entry.key.as_bytes());
        let content = fs::read(&entry.source).map_err(io_err(&entry.source))?;
        hasher.update((content.len() as u64).to_le_bytes());
        hasher.update(&content);
    }
    let digest = hasher.finalize();
    Ok(digest[..8].iter().map(|b| format!("{b:02x}")).collect())
}

fn modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).ok()?.modified().ok()
}

/// Removes any regular file or symlink occupying a directory slot between
/// `root` and `parent` (inclusive of `parent`), so `create_dir_all` can
/// succeed when a staged file becomes a directory. Only paths below `root`
/// are ever removed; the caller has already validated every key.
fn clear_file_ancestors(root: &Path, parent: &Path) -> Result<(), AssetError> {
    let Ok(relative) = parent.strip_prefix(root) else {
        return Ok(());
    };
    let mut path = root.to_path_buf();
    for component in relative.components() {
        path.push(component);
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => fs::remove_file(&path).map_err(io_err(&path))?,
            Err(_) => break,
        }
    }
    Ok(())
}

/// Makes `dest` hold exactly `manifest.txt` and `files/<key>` for every
/// entry of `set`. A file is copied only when its size or modification time
/// differs from the staged copy; staged files no longer in the set are
/// deleted.
pub fn stage(set: &AssetSet, dest: &Path) -> Result<StagedAssets, AssetError> {
    let files_dir = dest.join(FILES_DIR_NAME);
    // Refuse every unsafe key before any filesystem call, so a bad entry
    // touches nothing.
    for entry in &set.entries {
        let target = files_dir.join(&entry.key);
        let plain = Path::new(&entry.key)
            .components()
            .all(|c| matches!(c, Component::Normal(_)));
        if !is_valid_key(&entry.key) || !plain || !target.starts_with(&files_dir) {
            return Err(AssetError::InvalidKey(entry.key.clone()));
        }
    }
    fs::create_dir_all(&files_dir).map_err(io_err(&files_dir))?;
    let mut copied = 0;
    for entry in &set.entries {
        let target = files_dir.join(&entry.key);
        let source_time = modified(&entry.source);
        let current = fs::metadata(&target)
            .map(|m| m.is_file() && m.len() == entry.size)
            .unwrap_or(false)
            && source_time.is_some()
            && modified(&target) == source_time;
        if current {
            continue;
        }
        if let Some(parent) = target.parent() {
            clear_file_ancestors(&files_dir, parent)?;
            fs::create_dir_all(parent).map_err(io_err(parent))?;
        }
        if target.is_dir() {
            fs::remove_dir_all(&target).map_err(io_err(&target))?;
        } else if target.symlink_metadata().is_ok() {
            fs::remove_file(&target).map_err(io_err(&target))?;
        }
        fs::copy(&entry.source, &target).map_err(io_err(&target))?;
        if let Some(time) = source_time {
            fs::File::options()
                .write(true)
                .open(&target)
                .and_then(|file| file.set_modified(time))
                .map_err(io_err(&target))?;
        }
        copied += 1;
    }

    let keep: BTreeSet<&str> = set.entries.iter().map(|e| e.key.as_str()).collect();
    prune(&files_dir, "", &keep)?;
    for child in fs::read_dir(dest).map_err(io_err(dest))? {
        let child = child.map_err(io_err(dest))?;
        let name = child.file_name();
        if name != MANIFEST_NAME && name != FILES_DIR_NAME {
            let path = child.path();
            if path.is_dir() {
                fs::remove_dir_all(&path).map_err(io_err(&path))?;
            } else {
                fs::remove_file(&path).map_err(io_err(&path))?;
            }
        }
    }

    let stamp = stamp_of(set)?;
    let text = ManifestFile {
        stamp: stamp.clone(),
        entries: set
            .entries
            .iter()
            .map(|e| ManifestEntry {
                size: e.size,
                key: e.key.clone(),
            })
            .collect(),
    }
    .render()
    .map_err(|e| AssetError::InvalidKey(e.0))?;
    let manifest_path = dest.join(MANIFEST_NAME);
    if fs::read_to_string(&manifest_path).ok().as_deref() != Some(text.as_str()) {
        fs::write(&manifest_path, text).map_err(io_err(&manifest_path))?;
    }
    Ok(StagedAssets {
        stamp,
        file_count: set.entries.len(),
        copied,
    })
}

/// Deletes staged files not in `keep` and directories left empty.
fn prune(dir: &Path, prefix: &str, keep: &BTreeSet<&str>) -> Result<(), AssetError> {
    for child in fs::read_dir(dir).map_err(io_err(dir))? {
        let child = child.map_err(io_err(dir))?;
        let path = child.path();
        let name = child.file_name().to_string_lossy().into_owned();
        let key = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let is_real_dir = child.file_type().map_err(io_err(&path))?.is_dir();
        if is_real_dir {
            prune(&path, &key, keep)?;
            if fs::read_dir(&path).map_err(io_err(&path))?.next().is_none() {
                fs::remove_dir(&path).map_err(io_err(&path))?;
            }
        } else if !keep.contains(key.as_str()) {
            fs::remove_file(&path).map_err(io_err(&path))?;
        }
    }
    Ok(())
}

/// Removes the staged directory when present.
pub fn unstage(dest: &Path) -> Result<(), AssetError> {
    match fs::remove_dir_all(dest) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(io_err(dest)(e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest;
    use std::time::Duration;

    struct Temp(PathBuf);
    impl Temp {
        fn new(tag: &str) -> Self {
            use std::sync::atomic::{AtomicU32, Ordering};
            static COUNTER: AtomicU32 = AtomicU32::new(0);
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "frust-drive-assets-{tag}-{}-{n}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn write(&self, rel: &str, content: &str) {
            let path = self.0.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn manifest_with(include: &[&str]) -> Manifest {
        let list: Vec<String> = include.iter().map(|p| format!("{p:?}")).collect();
        manifest::parse(&format!(
            "[app]\nname = \"a\"\norg = \"dev.f0x\"\n[assets]\ninclude = [{}]\n",
            list.join(", ")
        ))
        .unwrap()
    }

    fn keys(set: &AssetSet) -> Vec<&str> {
        set.entries.iter().map(|e| e.key.as_str()).collect()
    }

    #[test]
    fn one_file() {
        let t = Temp::new("one");
        t.write("assets/logo.png", "png");
        let set = collect(&t.0, &manifest_with(&["assets/logo.png"])).unwrap();
        assert_eq!(keys(&set), ["assets/logo.png"]);
        assert_eq!(set.entries[0].size, 3);
        assert_eq!(set.entries[0].source, t.0.join("assets/logo.png"));
    }

    #[test]
    fn nested_directory_and_mixed_entries_sort_by_key() {
        let t = Temp::new("mixed");
        t.write("assets/images/a/b.png", "1");
        t.write("assets/images/z.png", "22");
        t.write("build/lens-data/m.bin", "333");
        t.write("assets/logo.png", "4444");
        let set = collect(
            &t.0,
            &manifest_with(&["build/lens-data/", "assets/logo.png", "assets/images/"]),
        )
        .unwrap();
        assert_eq!(
            keys(&set),
            [
                "assets/images/a/b.png",
                "assets/images/z.png",
                "assets/logo.png",
                "build/lens-data/m.bin"
            ]
        );
    }

    #[test]
    fn hidden_entries_inside_directories_are_skipped_and_counted() {
        let t = Temp::new("hidden");
        t.write("d/a.txt", "a");
        t.write("d/.DS_Store", "x");
        t.write("d/.cache/inner.txt", "y");
        let set = collect(&t.0, &manifest_with(&["d/"])).unwrap();
        assert_eq!(keys(&set), ["d/a.txt"]);
        assert_eq!(set.skipped_hidden, 2);
    }

    #[test]
    fn a_missing_or_empty_section_is_an_empty_set() {
        let t = Temp::new("empty");
        let none = manifest::parse("[app]\nname = \"a\"\norg = \"dev.f0x\"\n").unwrap();
        assert!(collect(&t.0, &none).unwrap().is_empty());
        assert!(collect(&t.0, &manifest_with(&[])).unwrap().is_empty());
    }

    #[test]
    fn errors_name_the_path() {
        let t = Temp::new("errors");
        t.write("f.txt", "f");
        t.write("d/x.txt", "x");

        let err = collect(&t.0, &manifest_with(&["nope.txt"])).unwrap_err();
        assert!(matches!(&err, AssetError::Missing(p) if p == "nope.txt"));
        let err = collect(&t.0, &manifest_with(&["nodir/"])).unwrap_err();
        assert!(matches!(&err, AssetError::Missing(p) if p == "nodir/"));
        let err = collect(&t.0, &manifest_with(&["d"])).unwrap_err();
        assert!(matches!(&err, AssetError::DirectoryNotMarked(p) if p == "d"));
        assert!(err.to_string().contains('d'));
        let err = collect(&t.0, &manifest_with(&["f.txt/"])).unwrap_err();
        assert!(matches!(&err, AssetError::FileMarkedAsDirectory(p) if p == "f.txt/"));
        let err = collect(&t.0, &manifest_with(&["f.txt", "f.txt"])).unwrap_err();
        assert!(matches!(&err, AssetError::Duplicate(k) if k == "f.txt"));
        let err = collect(&t.0, &manifest_with(&["d/", "d/x.txt"])).unwrap_err();
        assert!(matches!(&err, AssetError::Duplicate(k) if k == "d/x.txt"));
        for bad in ["../x", "/abs", "a\\b", ""] {
            let err = collect(&t.0, &manifest_with(&[bad])).unwrap_err();
            assert!(matches!(err, AssetError::UnsafePath { .. }), "{bad:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_outside_the_project_is_refused() {
        let t = Temp::new("symlink");
        let outside = Temp::new("symlink-outside");
        outside.write("secret.txt", "s");
        t.write("d/ok.txt", "ok");
        std::os::unix::fs::symlink(outside.0.join("secret.txt"), t.0.join("d/link.txt")).unwrap();
        let err = collect(&t.0, &manifest_with(&["d/"])).unwrap_err();
        assert!(matches!(err, AssetError::SymlinkOutsideProject(_)));
        std::os::unix::fs::symlink(outside.0.join("secret.txt"), t.0.join("top.txt")).unwrap();
        let err = collect(&t.0, &manifest_with(&["top.txt"])).unwrap_err();
        assert!(matches!(err, AssetError::SymlinkOutsideProject(_)));
    }

    #[cfg(unix)]
    #[test]
    fn a_file_name_with_a_tab_is_refused() {
        let t = Temp::new("tab");
        t.write("d/a\tb.txt", "x");
        let err = collect(&t.0, &manifest_with(&["d/"])).unwrap_err();
        assert!(matches!(err, AssetError::ForbiddenCharacter(_)));
    }

    #[cfg(unix)]
    #[test]
    fn a_non_utf8_file_name_is_refused() {
        use std::os::unix::ffi::OsStrExt;
        let t = Temp::new("utf8");
        fs::create_dir_all(t.0.join("d")).unwrap();
        let name = std::ffi::OsStr::from_bytes(b"bad\xff.txt");
        // Some filesystems refuse such names; there is nothing to test then.
        if fs::write(t.0.join("d").join(name), "x").is_err() {
            return;
        }
        let err = collect(&t.0, &manifest_with(&["d/"])).unwrap_err();
        assert!(matches!(err, AssetError::NonUtf8(_)));
    }

    fn staged_set(t: &Temp, include: &[&str]) -> AssetSet {
        collect(&t.0, &manifest_with(include)).unwrap()
    }

    #[test]
    fn stage_lays_out_files_and_manifest() {
        let t = Temp::new("stage");
        t.write("assets/a.txt", "aa");
        t.write("assets/sub/b.txt", "b");
        let set = staged_set(&t, &["assets/"]);
        let dest = t.0.join("out").join("frust_assets");
        let staged = stage(&set, &dest).unwrap();
        assert_eq!(staged.file_count, 2);
        assert_eq!(staged.copied, 2);
        assert_eq!(
            fs::read_to_string(dest.join("files/assets/a.txt")).unwrap(),
            "aa"
        );
        assert_eq!(
            fs::read_to_string(dest.join("files/assets/sub/b.txt")).unwrap(),
            "b"
        );
        let parsed =
            ManifestFile::parse(&fs::read_to_string(dest.join(MANIFEST_NAME)).unwrap()).unwrap();
        assert_eq!(parsed.stamp, staged.stamp);
        let listed: Vec<_> = parsed
            .entries
            .iter()
            .map(|e| (e.size, e.key.as_str()))
            .collect();
        assert_eq!(listed, [(2, "assets/a.txt"), (1, "assets/sub/b.txt")]);
        let mut top: Vec<_> = fs::read_dir(&dest)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        top.sort();
        assert_eq!(top, ["files", "manifest.txt"]);
    }

    #[test]
    fn a_second_stage_copies_nothing() {
        let t = Temp::new("again");
        t.write("a.txt", "aa");
        let set = staged_set(&t, &["a.txt"]);
        let dest = t.0.join("out");
        assert_eq!(stage(&set, &dest).unwrap().copied, 1);
        let target = dest.join("files/a.txt");
        let before = fs::metadata(&target).unwrap().modified().unwrap();
        let second = stage(&set, &dest).unwrap();
        assert_eq!(second.copied, 0);
        assert_eq!(fs::metadata(&target).unwrap().modified().unwrap(), before);
    }

    #[test]
    fn a_changed_file_is_copied_again_and_changes_the_stamp() {
        let t = Temp::new("changed");
        t.write("a.txt", "one");
        let dest = t.0.join("out");
        let first = stage(&staged_set(&t, &["a.txt"]), &dest).unwrap();
        // Same size, different content and a later modification time.
        t.write("a.txt", "two");
        let later = SystemTime::now() + Duration::from_secs(60);
        fs::File::options()
            .write(true)
            .open(t.0.join("a.txt"))
            .unwrap()
            .set_modified(later)
            .unwrap();
        let second = stage(&staged_set(&t, &["a.txt"]), &dest).unwrap();
        assert_eq!(second.copied, 1);
        assert_ne!(first.stamp, second.stamp);
        assert_eq!(fs::read_to_string(dest.join("files/a.txt")).unwrap(), "two");
    }

    #[test]
    fn the_same_content_gives_the_same_stamp() {
        let t = Temp::new("stamp");
        t.write("a.txt", "one");
        t.write("d/b.txt", "two");
        let set = staged_set(&t, &["a.txt", "d/"]);
        let first = stage(&set, &t.0.join("out1")).unwrap();
        let second = stage(&set, &t.0.join("out2")).unwrap();
        assert_eq!(first.stamp, second.stamp);
        assert_eq!(first.stamp.len(), 16);
    }

    #[test]
    fn removing_an_entry_removes_its_staged_file() {
        let t = Temp::new("remove");
        t.write("a.txt", "a");
        t.write("d/b.txt", "b");
        let dest = t.0.join("out");
        stage(&staged_set(&t, &["a.txt", "d/"]), &dest).unwrap();
        assert!(dest.join("files/d/b.txt").exists());
        let staged = stage(&staged_set(&t, &["a.txt"]), &dest).unwrap();
        assert_eq!(staged.file_count, 1);
        assert!(!dest.join("files/d").exists());
        assert!(dest.join("files/a.txt").exists());
        let parsed =
            ManifestFile::parse(&fs::read_to_string(dest.join(MANIFEST_NAME)).unwrap()).unwrap();
        assert_eq!(parsed.entries.len(), 1);
    }

    #[test]
    fn unstage_removes_the_directory_and_tolerates_absence() {
        let t = Temp::new("unstage");
        t.write("a.txt", "a");
        let dest = t.0.join("out");
        stage(&staged_set(&t, &["a.txt"]), &dest).unwrap();
        unstage(&dest).unwrap();
        assert!(!dest.exists());
        unstage(&dest).unwrap();
    }

    #[test]
    fn a_root_declaration_is_refused_and_writes_nothing() {
        let t = Temp::new("root");
        t.write("Cargo.toml", "x");
        for bad in ["./", ".", "././"] {
            let err = collect(&t.0, &manifest_with(&[bad])).unwrap_err();
            assert!(
                matches!(err, AssetError::ProjectRoot(_) | AssetError::HiddenPath(_)),
                "{bad:?}: {err}"
            );
            assert!(
                err.to_string().contains(bad.trim_end_matches('/')),
                "{bad:?}"
            );
        }
        assert_eq!(fs::read_dir(&t.0).unwrap().count(), 1);
    }

    #[test]
    fn a_leading_dot_slash_is_normalised_away() {
        let t = Temp::new("dotslash");
        t.write("assets/a.txt", "a");
        let set = collect(&t.0, &manifest_with(&["./assets/"])).unwrap();
        assert_eq!(keys(&set), ["assets/a.txt"]);
        let set = collect(&t.0, &manifest_with(&["./assets/a.txt"])).unwrap();
        assert_eq!(keys(&set), ["assets/a.txt"]);
    }

    #[test]
    fn a_declared_dot_named_path_is_refused() {
        let t = Temp::new("dotdecl");
        t.write("config/.env", "s");
        t.write(".hidden/x.txt", "x");
        for bad in ["config/.env", ".hidden/", ".hidden/x.txt"] {
            let err = collect(&t.0, &manifest_with(&[bad])).unwrap_err();
            assert!(
                matches!(&err, AssetError::HiddenPath(p) if p == bad),
                "{bad:?}"
            );
            assert!(err.to_string().contains("hidden"));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_backslash_or_control_file_name_in_a_directory_is_an_error() {
        let t = Temp::new("badname");
        t.write("d/a\\b.txt", "x");
        let err = collect(&t.0, &manifest_with(&["d/"])).unwrap_err();
        assert!(matches!(&err, AssetError::ForbiddenCharacter(p) if p.ends_with("a\\b.txt")));
        assert!(err.to_string().contains("a\\b.txt"));
        let t = Temp::new("badname2");
        t.write("d/a\u{7}b.txt", "x");
        let err = collect(&t.0, &manifest_with(&["d/"])).unwrap_err();
        assert!(matches!(err, AssetError::ForbiddenCharacter(_)));
    }

    #[test]
    fn stage_refuses_keys_that_could_leave_the_directory() {
        let t = Temp::new("escape");
        t.write("src.txt", "s");
        // Every key here can only resolve under the temp directory, even if
        // the check were missing: the `..` keys aim at a sentinel inside it,
        // and the absolute key is a path inside it (a join with an absolute
        // key replaces the base, so it would land exactly there).
        let sentinel = t.0.join("sentinel.txt");
        fs::write(&sentinel, "keep").unwrap();
        let absolute = t.0.join("absolute.txt");
        let absolute_key = absolute.to_str().unwrap().replace('\\', "/");
        assert!(Path::new(&absolute_key).is_absolute());
        for key in [
            absolute_key.as_str(),
            "../sentinel.txt",
            "a/../../sentinel.txt",
            "",
            "a//b",
        ] {
            let set = AssetSet {
                entries: vec![AssetEntry {
                    key: key.into(),
                    source: t.0.join("src.txt"),
                    size: 1,
                }],
                skipped_hidden: 0,
            };
            let dest = t.0.join("out").join("stage");
            let err = stage(&set, &dest).unwrap_err();
            assert!(matches!(err, AssetError::InvalidKey(_)), "{key:?}");
            assert!(!dest.exists(), "{key:?} created the destination");
            assert_eq!(fs::read_to_string(&sentinel).unwrap(), "keep");
            assert!(!absolute.exists(), "{key:?} wrote through an absolute key");
        }
        let mut top: Vec<_> = fs::read_dir(&t.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        top.sort();
        assert_eq!(top, ["sentinel.txt", "src.txt"]);
    }

    fn single(t: &Temp, key: &str, source: &str) -> AssetSet {
        AssetSet {
            entries: vec![AssetEntry {
                key: key.into(),
                source: t.0.join(source),
                size: fs::metadata(t.0.join(source)).unwrap().len(),
            }],
            skipped_hidden: 0,
        }
    }

    #[test]
    fn a_staged_file_becomes_a_directory() {
        let t = Temp::new("file-to-dir");
        t.write("src.txt", "one");
        t.write("deep.txt", "two");
        let dest = t.0.join("out");
        stage(&single(&t, "a", "src.txt"), &dest).unwrap();
        assert!(dest.join("files/a").is_file());
        stage(&single(&t, "a/b.txt", "src.txt"), &dest).unwrap();
        assert_eq!(
            fs::read_to_string(dest.join("files/a/b.txt")).unwrap(),
            "one"
        );
        // Two levels: `a/b` is a file, then `a/b/c.txt` is wanted.
        stage(&single(&t, "a/b", "deep.txt"), &dest).unwrap();
        assert!(dest.join("files/a/b").is_file());
        stage(&single(&t, "a/b/c.txt", "deep.txt"), &dest).unwrap();
        assert_eq!(
            fs::read_to_string(dest.join("files/a/b/c.txt")).unwrap(),
            "two"
        );
    }

    #[test]
    fn a_staged_directory_becomes_a_file() {
        let t = Temp::new("dir-to-file");
        t.write("src.txt", "one");
        let dest = t.0.join("out");
        stage(&single(&t, "a/b.txt", "src.txt"), &dest).unwrap();
        assert!(dest.join("files/a").is_dir());
        stage(&single(&t, "a", "src.txt"), &dest).unwrap();
        assert_eq!(fs::read_to_string(dest.join("files/a")).unwrap(), "one");
    }

    #[test]
    fn a_refused_key_touches_nothing_already_staged() {
        let t = Temp::new("refuse-keeps");
        t.write("src.txt", "s");
        let dest = t.0.join("out");
        stage(&single(&t, "a", "src.txt"), &dest).unwrap();
        // Where `files/../outside.txt` would land if the key were followed.
        let outside = dest.join("outside.txt");
        fs::write(&outside, "keep").unwrap();
        let set = AssetSet {
            entries: vec![
                AssetEntry {
                    key: "a/b.txt".into(),
                    source: t.0.join("src.txt"),
                    size: 1,
                },
                AssetEntry {
                    key: "../outside.txt".into(),
                    source: t.0.join("src.txt"),
                    size: 1,
                },
            ],
            skipped_hidden: 0,
        };
        assert!(matches!(
            stage(&set, &dest).unwrap_err(),
            AssetError::InvalidKey(_)
        ));
        assert!(dest.join("files/a").is_file());
        assert_eq!(fs::read_to_string(&outside).unwrap(), "keep");
    }
}
