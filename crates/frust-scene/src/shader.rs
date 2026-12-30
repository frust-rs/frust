//! [`ShaderProgram`]: a runtime fragment-shader handle (WGSL source), and
//! [`ShaderParams`]: the values an app passes to one draw of it.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Process-unique id counter backing [`ShaderProgram::new`].
static NEXT_SHADER_PROGRAM_ID: AtomicU64 = AtomicU64::new(1);

/// A runtime fragment-shader program (WGSL source) — the Frust analog of
/// Flutter's `FragmentProgram`.
///
/// This is a renderer contract, not a scene-layer dependency: the WGSL
/// source is carried here as an opaque string (precedent:
/// `frust_theme::GlassMaterial::blur_radius_intent`, a future-backend
/// contract that is likewise plain data rather than a compiled resource) —
/// only the render backend compiles it into a GPU pipeline.
///
/// **Alpha contract**: the shader's output is taken as **premultiplied** —
/// the convention every paint in a Frust frame travels in. A shader returning
/// `vec4(rgb, a)` must have already multiplied `rgb` by `a`; the result is
/// composited over what is behind it, so a translucent or fully transparent
/// fragment shows the scene beneath rather than black. Opaque output
/// (`a = 1.0`) is unaffected by the convention and needs nothing done to it.
#[derive(Clone, Debug)]
pub struct ShaderProgram {
    /// Process-unique id, minted fresh by [`ShaderProgram::new`] and shared
    /// across `Clone` — the compile-once cache key `frust-render` uses to
    /// avoid recompiling the same WGSL source every frame.
    id: u64,
    /// WGSL fragment source. `Arc<str>` keeps a clone cheap (a handle copy,
    /// not a string copy) and `Send` (no `Sync` requirement) — the Scene:
    /// Send tripwire (`lib.rs`) this payload must satisfy for the
    /// render-thread split.
    source: Arc<str>,
}

impl ShaderProgram {
    /// Wraps `wgsl` in a new program handle, minting a fresh process-unique
    /// id.
    ///
    /// `Clone` shares the id — see the `id` field's doc comment.
    ///
    /// # Cache-once contract
    ///
    /// Call this **once** per distinct shader and retain (or `Clone`) the
    /// result — never mint a fresh `ShaderProgram` every frame or rebuild.
    /// The renderer's shader-effects engine compiles and caches a GPU
    /// pipeline keyed by [`id()`](Self::id): a fresh id every frame is a
    /// permanent cache miss, forcing a full pipeline recompile (plus
    /// target/registration churn) every single frame instead of the
    /// intended compile-once-then-reuse cost.
    ///
    /// Create it once in retained state — a `Component`'s `init`, or other
    /// `Widget`/`View` state built once and reused — and clone the handle
    /// (cheap: an `Arc` handle copy, sharing the id) wherever it's drawn
    /// thereafter. A `View`'s own `build` method is a correct create-once
    /// hook too: it constructs the retained widget exactly once, so minting
    /// a program there is fine. Do **not** call `ShaderProgram::new` inline
    /// inside a widget's `paint` method (runs every frame) or inside a
    /// `Component`'s `build` (re-runs every rebuild) — both mint a new id on
    /// every call. See `examples/shadertoy/src/shaders.rs`'s `all()` for the
    /// reference pattern: a registry built once and reused.
    pub fn new(wgsl: impl Into<Arc<str>>) -> Self {
        let id = NEXT_SHADER_PROGRAM_ID.fetch_add(1, Ordering::Relaxed);
        Self {
            id,
            source: wgsl.into(),
        }
    }

    /// The process-unique id, stable across `Clone`.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The WGSL fragment source.
    pub fn source(&self) -> &str {
        &self.source
    }
}

/// Eight app-chosen `f32` values one shader draw carries, all zero by default.
///
/// The fragment source reads value `i` as `frust_u.params[i / 4][i % 4]`: the
/// first four are `frust_u.params[0].xyzw`, the last four
/// `frust_u.params[1].xyzw`. What each one means is between the app and its
/// shader; changing a value costs a uniform write, never a recompile.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ShaderParams([f32; Self::LEN]);

impl ShaderParams {
    /// How many values a draw carries.
    pub const LEN: usize = 8;

    /// Params holding `values`, in index order.
    pub const fn new(values: [f32; Self::LEN]) -> Self {
        Self(values)
    }

    /// These params with value `index` replaced by `value`.
    ///
    /// An `index` of [`Self::LEN`] or more is a caller bug: it panics in a
    /// build with debug assertions and is ignored without them.
    #[must_use]
    pub fn with(mut self, index: usize, value: f32) -> Self {
        debug_assert!(
            index < Self::LEN,
            "shader param index {index} is out of range (0..{})",
            Self::LEN
        );
        if let Some(slot) = self.0.get_mut(index) {
            *slot = value;
        }
        self
    }

    /// The values, in index order.
    pub const fn values(&self) -> [f32; Self::LEN] {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_mints_unique_ids() {
        let a = ShaderProgram::new("fn a() {}");
        let b = ShaderProgram::new("fn b() {}");
        assert_ne!(a.id(), b.id());
    }

    #[test]
    fn new_mints_unique_ids_across_threads() {
        let handles: Vec<_> = (0..8)
            .map(|i| std::thread::spawn(move || ShaderProgram::new(format!("fn s{i}() {{}}")).id()))
            .collect();
        let mut ids: Vec<u64> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 8, "all ids must be unique across threads");
    }

    #[test]
    fn clone_shares_id() {
        let a = ShaderProgram::new("fn a() {}");
        let b = a.clone();
        assert_eq!(a.id(), b.id());
    }

    #[test]
    fn source_round_trips() {
        let program = ShaderProgram::new("fn main() {}");
        assert_eq!(program.source(), "fn main() {}");
    }

    #[test]
    fn params_default_to_zero_and_keep_index_order() {
        assert_eq!(ShaderParams::default().values(), [0.0; 8]);
        let values = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
        assert_eq!(ShaderParams::new(values).values(), values);
    }

    #[test]
    fn with_replaces_one_value() {
        let params = ShaderParams::default().with(0, 0.25).with(7, 9.0);
        assert_eq!(params.values(), [0.25, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 9.0]);
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "out of range")]
    fn with_asserts_on_an_index_past_the_end() {
        let _ = ShaderParams::default().with(8, 1.0);
    }

    #[test]
    #[cfg(not(debug_assertions))]
    fn with_ignores_an_index_past_the_end() {
        assert_eq!(
            ShaderParams::default().with(8, 1.0),
            ShaderParams::default()
        );
    }
}
