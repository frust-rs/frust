//! Native library section: the vehicle for the `[[native-library]]` row in `frust.toml`. A **Load**
//! press asks `frust::paths::native_library("probe")` where the bundled library is, loads it with
//! the platform loader, calls `probe_version` and `probe_add`, and shows the path and both results
//! (or the loader's error text). Web has no loader, so the page says so.

use frust::{
    Component, EdgeInsets, Get, Padding, RwSignal, Set, SizedBox, Theme, View, button, column,
    text, use_context,
};

/// The library name declared in `frust.toml`.
const LIBRARY_NAME: &str = "probe";

/// The operands the page passes to `probe_add`.
const ADD_OPERANDS: (i32, i32) = (40, 2);

/// What a press found. The page shows [`Outcome::lines`].
#[derive(Clone, Debug, PartialEq, Eq)]
enum Outcome {
    /// Nothing pressed yet.
    Idle,
    /// The platform has no dynamic loader (web); only the wasm build constructs it.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    Unsupported,
    /// `native_library` returned `None`: the app carries no such library.
    NotBundled,
    /// The loader or symbol lookup failed.
    LoadFailed { path: String, error: String },
    /// Both calls returned.
    Called {
        path: String,
        version: u32,
        sum: i32,
    },
}

impl Outcome {
    /// The text shown for this outcome, one line per entry.
    fn lines(&self) -> Vec<String> {
        match self {
            Outcome::Idle => vec!["Press Load to look up and load the probe library.".to_string()],
            Outcome::Unsupported => vec!["Native libraries: not supported on web".to_string()],
            Outcome::NotBundled => vec!["Library path: not bundled".to_string()],
            Outcome::LoadFailed { path, error } => {
                vec![
                    format!("Library path: {path}"),
                    format!("Load failed: {error}"),
                ]
            }
            Outcome::Called { path, version, sum } => vec![
                format!("Library path: {path}"),
                format!("probe_version() = {version}"),
                format!("probe_add({}, {}) = {sum}", ADD_OPERANDS.0, ADD_OPERANDS.1),
            ],
        }
    }
}

/// See the page-fn contract in [`crate::pages`].
pub fn page(_state: &crate::PlaygroundState) -> impl View<crate::PlaygroundState> {
    frust::component(NativeLibraryPage)
}

#[derive(Default)]
struct NativeLibraryPage;

struct NativeLibraryPageState {
    outcome: RwSignal<Outcome>,
}

impl Component for NativeLibraryPage {
    type State = NativeLibraryPageState;

    fn init(&self) -> NativeLibraryPageState {
        NativeLibraryPageState {
            outcome: RwSignal::new(Outcome::Idle),
        }
    }

    fn build(&self, state: &mut NativeLibraryPageState) -> impl View<NativeLibraryPageState> {
        let theme = use_context::<Theme>().unwrap_or_else(frust_material::baseline);
        let accent = theme.scheme().primary;
        let muted = theme.scheme().on_surface_variant;

        let mut readout = column();
        for line in state.outcome.get().lines() {
            readout = readout.child(text(line).size(13.0));
        }

        Padding(
            EdgeInsets::all(16.0),
            column()
                .child(text("Native library").size(13.0).color(accent))
                .child(
                    text(
                        "Loads the `probe` library declared in frust.toml through \
                         frust::paths::native_library, then calls probe_version and probe_add.",
                    )
                    .size(11.0)
                    .color(muted),
                )
                .child(SizedBox(None, Some(12.0)))
                .child(button("Load", |state: &mut NativeLibraryPageState| {
                    state.outcome.set(probe());
                }))
                .child(SizedBox(None, Some(8.0)))
                .child(readout),
        )
    }
}

#[cfg(target_arch = "wasm32")]
fn probe() -> Outcome {
    Outcome::Unsupported
}

#[cfg(not(target_arch = "wasm32"))]
fn probe() -> Outcome {
    let Some(path) = frust::paths::native_library(LIBRARY_NAME) else {
        return Outcome::NotBundled;
    };
    let shown = path.display().to_string();
    // SAFETY: the probe library has no initialisers, and both symbols are looked up with the
    // exact C signatures `probe-lib/src/lib.rs` exports.
    let result = unsafe {
        libloading::Library::new(&path).and_then(|lib| {
            let version = *lib.get::<unsafe extern "C" fn() -> u32>(b"probe_version\0")?;
            let add = *lib.get::<unsafe extern "C" fn(i32, i32) -> i32>(b"probe_add\0")?;
            Ok((version(), add(ADD_OPERANDS.0, ADD_OPERANDS.1)))
        })
    };
    match result {
        Ok((version, sum)) => Outcome::Called {
            path: shown,
            version,
            sum,
        },
        Err(error) => Outcome::LoadFailed {
            path: shown,
            error: error.to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_outcome_reads_its_own_text() {
        assert_eq!(
            Outcome::Unsupported.lines(),
            ["Native libraries: not supported on web"]
        );
        assert_eq!(Outcome::NotBundled.lines(), ["Library path: not bundled"]);
        assert!(Outcome::Idle.lines()[0].contains("Load"));
        assert_eq!(
            Outcome::LoadFailed {
                path: "/x/libprobe.dylib".into(),
                error: "no such file".into()
            }
            .lines(),
            [
                "Library path: /x/libprobe.dylib",
                "Load failed: no such file"
            ]
        );
        assert_eq!(
            Outcome::Called {
                path: "/x/libprobe.dylib".into(),
                version: 7,
                sum: 42
            }
            .lines(),
            [
                "Library path: /x/libprobe.dylib",
                "probe_version() = 7",
                "probe_add(40, 2) = 42"
            ]
        );
    }

    #[test]
    fn an_unbundled_run_reports_not_bundled_or_a_load_error() {
        // Under `cargo test` no library is staged, so the lookup finds nothing or the load fails.
        #[cfg(not(target_arch = "wasm32"))]
        assert!(matches!(
            probe(),
            Outcome::NotBundled | Outcome::LoadFailed { .. }
        ));
    }
}
