//! Raw bindings to [llama.cpp](https://github.com/ggml-org/llama.cpp) and its `mtmd` vision
//! library, built from a pinned submodule.
//!
//! Every function is the C function of the same name; its contract is the comment in the C header.

#[allow(
    clippy::all,
    dead_code,
    non_camel_case_types,
    non_snake_case,
    non_upper_case_globals
)]
mod bindings;

pub use bindings::*;

/// The llama.cpp release the submodule is pinned to. `scripts/bump.sh` rewrites it.
pub const LLAMA_CPP_TAG: &str = "b13887";

/// The commit of [`LLAMA_CPP_TAG`]. `scripts/bump.sh` rewrites it.
pub const LLAMA_CPP_COMMIT: &str = "1eaa3059aaa0c7d61c950bf6a35657cec2582816";
