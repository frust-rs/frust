//! Assets section: the vehicle for the `[assets]` table in `frust.toml`. The page exercises every
//! call of `frust::assets` against the `assets/probe/` directory the app declares: the bundle's
//! stamp and keys (`stamp`, `list`), a text file read with `load_async`, an image read the same
//! way and decoded with `ImageSource::decode`, and the real-file views (`dir`, `path`) read back
//! with `std::fs`. Web has no file system for assets, so the path rows say so.

use frust::{
    Component, EdgeInsets, Get, Image, ImageFit, ImageSource, Padding, RwSignal, Set, SizedBox,
    Theme, View, button, column, spawn_local, text, use_context,
};

/// The declared asset directory, as a key prefix.
const PROBE_DIR: &str = "assets/probe";
/// A text asset in it.
const HELLO_KEY: &str = "assets/probe/hello.txt";
/// An image asset in it.
const TILE_KEY: &str = "assets/probe/tile.png";
/// A binary asset under an underscore-prefixed directory (checks Android packaging).
const DATA_KEY: &str = "assets/probe/_nested/data.bin";

/// What the stamp and key listing found.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Listing {
    stamp: Result<String, String>,
    keys: Result<Vec<String>, String>,
}

impl Listing {
    fn read() -> Self {
        Listing {
            stamp: frust::assets::stamp().map_err(|e| e.to_string()),
            keys: frust::assets::list().map_err(|e| e.to_string()),
        }
    }

    fn lines(&self) -> Vec<String> {
        let mut lines = vec![match &self.stamp {
            Ok(stamp) => format!("Stamp: {stamp}"),
            Err(error) => format!("Stamp failed: {error}"),
        }];
        match &self.keys {
            Ok(keys) => {
                lines.push(format!("Keys: {}", keys.len()));
                lines.extend(keys.iter().map(|key| format!("  {key}")));
            }
            Err(error) => lines.push(format!("List failed: {error}")),
        }
        lines
    }
}

/// The result of an asynchronous read of one asset.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Fetch<T> {
    Loading,
    Failed(String),
    Ready(T),
}

/// The text shown for the `hello.txt` read.
fn hello_line(fetch: &Fetch<String>) -> String {
    match fetch {
        Fetch::Loading => format!("{HELLO_KEY}: loading"),
        Fetch::Failed(error) => format!("{HELLO_KEY}: load failed: {error}"),
        Fetch::Ready(body) => format!("{HELLO_KEY}: {}", body.trim_end()),
    }
}

/// The text shown for the `tile.png` read and decode; the pixel size when it decoded.
fn tile_line(fetch: &Fetch<(u32, u32)>) -> String {
    match fetch {
        Fetch::Loading => format!("{TILE_KEY}: loading"),
        Fetch::Failed(error) => format!("{TILE_KEY}: {error}"),
        Fetch::Ready((w, h)) => format!("{TILE_KEY}: decoded {w}x{h}"),
    }
}

/// What the real-file views found. Built only off the web.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Paths {
    /// Web has no real files for assets; only the wasm build constructs it.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    Unsupported,
    Found {
        dir: Result<(String, Result<Vec<String>, String>), String>,
        data: Result<(String, Result<u64, String>), String>,
    },
}

impl Paths {
    fn lines(&self) -> Vec<String> {
        match self {
            Paths::Unsupported => vec![
                "dir(): not supported on web".to_string(),
                "path(): not supported on web".to_string(),
            ],
            Paths::Found { dir, data } => {
                let mut lines = Vec::new();
                match dir {
                    Ok((shown, Ok(names))) => {
                        lines.push(format!("dir({PROBE_DIR:?}): {shown}"));
                        lines.push(format!("Files there: {}", names.join(", ")));
                    }
                    Ok((shown, Err(error))) => {
                        lines.push(format!("dir({PROBE_DIR:?}): {shown}"));
                        lines.push(format!("Read failed: {error}"));
                    }
                    Err(error) => lines.push(format!("dir({PROBE_DIR:?}) failed: {error}")),
                }
                match data {
                    Ok((shown, Ok(len))) => {
                        lines.push(format!("path({DATA_KEY:?}): {shown}"));
                        lines.push(format!("Length: {len} bytes"));
                    }
                    Ok((shown, Err(error))) => {
                        lines.push(format!("path({DATA_KEY:?}): {shown}"));
                        lines.push(format!("Metadata failed: {error}"));
                    }
                    Err(error) => lines.push(format!("path({DATA_KEY:?}) failed: {error}")),
                }
                lines
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn read_paths() -> Paths {
    Paths::Unsupported
}

#[cfg(not(target_arch = "wasm32"))]
fn read_paths() -> Paths {
    let dir = frust::assets::dir(PROBE_DIR)
        .map(|path| {
            let names = std::fs::read_dir(&path)
                .map(|entries| {
                    let mut names: Vec<String> = entries
                        .filter_map(Result::ok)
                        .map(|entry| entry.file_name().to_string_lossy().into_owned())
                        .collect();
                    names.sort();
                    names
                })
                .map_err(|e| e.to_string());
            (path.display().to_string(), names)
        })
        .map_err(|e| e.to_string());
    let data = frust::assets::path(DATA_KEY)
        .map(|path| {
            let len = std::fs::metadata(&path)
                .map(|meta| meta.len())
                .map_err(|e| e.to_string());
            (path.display().to_string(), len)
        })
        .map_err(|e| e.to_string());
    Paths::Found { dir, data }
}

/// See the page-fn contract in [`crate::pages`].
pub fn page(_state: &crate::PlaygroundState) -> impl View<crate::PlaygroundState> {
    frust::component(AssetsPage)
}

#[derive(Default)]
struct AssetsPage;

struct AssetsPageState {
    listing: RwSignal<Listing>,
    hello: RwSignal<Fetch<String>>,
    tile: RwSignal<Fetch<(u32, u32)>>,
    image: RwSignal<Option<ImageSource>>,
    paths: RwSignal<Paths>,
}

impl AssetsPageState {
    /// Read everything again: the listing and paths now, the two asset reads asynchronously.
    fn refresh(&self) {
        self.listing.set(Listing::read());
        self.paths.set(read_paths());
        self.hello.set(Fetch::Loading);
        self.tile.set(Fetch::Loading);
        self.image.set(None);
        let hello = self.hello;
        spawn_local(async move {
            hello.set(match frust::assets::load_async(HELLO_KEY).await {
                Ok(bytes) => Fetch::Ready(String::from_utf8_lossy(&bytes).into_owned()),
                Err(error) => Fetch::Failed(error.to_string()),
            });
        });
        let (tile, image) = (self.tile, self.image);
        spawn_local(async move {
            let decoded = match frust::assets::load_async(TILE_KEY).await {
                Ok(bytes) => ImageSource::decode(&bytes).map_err(|e| e.to_string()),
                Err(error) => Err(format!("load failed: {error}")),
            };
            match decoded {
                Ok(source) => {
                    let size = source.natural_size();
                    tile.set(Fetch::Ready((size.width as u32, size.height as u32)));
                    image.set(Some(source));
                }
                Err(error) => tile.set(Fetch::Failed(error)),
            }
        });
    }
}

impl Component for AssetsPage {
    type State = AssetsPageState;

    fn init(&self) -> AssetsPageState {
        let state = AssetsPageState {
            listing: RwSignal::new(Listing::read()),
            hello: RwSignal::new(Fetch::Loading),
            tile: RwSignal::new(Fetch::Loading),
            image: RwSignal::new(None),
            paths: RwSignal::new(read_paths()),
        };
        state.refresh();
        state
    }

    fn build(&self, state: &mut AssetsPageState) -> impl View<AssetsPageState> {
        let theme = use_context::<Theme>().unwrap_or_else(frust_material::baseline);
        let accent = theme.scheme().primary;
        let muted = theme.scheme().on_surface_variant;

        let mut readout = column();
        for line in state.listing.get().lines() {
            readout = readout.child(text(line).size(13.0));
        }
        readout = readout
            .child(SizedBox(None, Some(8.0)))
            .child(text(hello_line(&state.hello.get())).size(13.0))
            .child(SizedBox(None, Some(8.0)))
            .child(text(tile_line(&state.tile.get())).size(13.0));
        if let Some(source) = state.image.get() {
            readout = readout.child(
                SizedBox(Some(64.0), Some(64.0))
                    .child(Image(source).fit(ImageFit::Contain).label("tile.png")),
            );
        }
        readout = readout.child(SizedBox(None, Some(8.0)));
        for line in state.paths.get().lines() {
            readout = readout.child(text(line).size(13.0));
        }

        Padding(
            EdgeInsets::all(16.0),
            column()
                .child(text("Assets").size(13.0).color(accent))
                .child(
                    text(
                        "Reads the assets/probe directory declared in frust.toml through \
                         frust::assets: stamp, list, load_async, dir and path.",
                    )
                    .size(11.0)
                    .color(muted),
                )
                .child(SizedBox(None, Some(12.0)))
                .child(button("Reload", |state: &mut AssetsPageState| {
                    state.refresh();
                }))
                .child(SizedBox(None, Some(8.0)))
                .child(readout),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_listing_reads_its_stamp_and_keys() {
        let listing = Listing {
            stamp: Ok("abc".into()),
            keys: Ok(vec!["assets/probe/hello.txt".into()]),
        };
        assert_eq!(
            listing.lines(),
            ["Stamp: abc", "Keys: 1", "  assets/probe/hello.txt"]
        );
        let failed = Listing {
            stamp: Err("nothing bundled".into()),
            keys: Err("nothing bundled".into()),
        };
        assert_eq!(
            failed.lines(),
            [
                "Stamp failed: nothing bundled",
                "List failed: nothing bundled"
            ]
        );
    }

    #[test]
    fn each_fetch_reads_its_own_text() {
        assert_eq!(
            hello_line(&Fetch::Loading),
            "assets/probe/hello.txt: loading"
        );
        assert_eq!(
            hello_line(&Fetch::Failed("gone".into())),
            "assets/probe/hello.txt: load failed: gone"
        );
        assert_eq!(
            hello_line(&Fetch::Ready("hi\n".into())),
            "assets/probe/hello.txt: hi"
        );
        assert_eq!(
            tile_line(&Fetch::Ready((32, 32))),
            "assets/probe/tile.png: decoded 32x32"
        );
        assert_eq!(
            tile_line(&Fetch::Failed("bad".into())),
            "assets/probe/tile.png: bad"
        );
    }

    #[test]
    fn each_path_outcome_reads_its_own_text() {
        assert_eq!(
            Paths::Unsupported.lines(),
            [
                "dir(): not supported on web",
                "path(): not supported on web"
            ]
        );
        let found = Paths::Found {
            dir: Ok(("/d".into(), Ok(vec!["hello.txt".into(), "tile.png".into()]))),
            data: Ok(("/d/_nested/data.bin".into(), Ok(16))),
        };
        assert_eq!(
            found.lines(),
            [
                "dir(\"assets/probe\"): /d",
                "Files there: hello.txt, tile.png",
                "path(\"assets/probe/_nested/data.bin\"): /d/_nested/data.bin",
                "Length: 16 bytes"
            ]
        );
        let failed = Paths::Found {
            dir: Err("not found".into()),
            data: Ok(("/x".into(), Err("denied".into()))),
        };
        assert_eq!(
            failed.lines(),
            [
                "dir(\"assets/probe\") failed: not found",
                "path(\"assets/probe/_nested/data.bin\"): /x",
                "Metadata failed: denied"
            ]
        );
    }

    #[test]
    fn the_bundled_tile_is_a_small_png_that_decodes() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/probe");
        let bytes = std::fs::read(dir.join("tile.png")).unwrap();
        assert!(bytes.len() < 10_000);
        assert!(ImageSource::decode(&bytes).is_ok());
        assert_eq!(
            std::fs::read(dir.join("_nested/data.bin")).unwrap().len(),
            16
        );
    }
}
