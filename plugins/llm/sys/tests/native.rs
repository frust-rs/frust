//! Checks that the native libraries link and that the committed bindings match the submodule.
//! The struct layout tests are bindgen's compile-time assertions in `src/bindings.rs`.

use std::ffi::CStr;
use std::fs;
use std::path::Path;

use sha2::{Digest, Sha256};

/// Every upstream header the bindings are generated from, in the order
/// `scripts/gen-bindings.sh` hashes them.
const HEADERS: [&str; 9] = [
    "include/llama.h",
    "ggml/include/ggml.h",
    "ggml/include/ggml-alloc.h",
    "ggml/include/ggml-backend.h",
    "ggml/include/ggml-cpu.h",
    "ggml/include/ggml-opt.h",
    "ggml/include/gguf.h",
    "tools/mtmd/mtmd.h",
    "tools/mtmd/mtmd-helper.h",
];

#[test]
fn backend_initialises_and_frees() {
    // SAFETY: init and free are paired, and no other test touches the backend's global state.
    unsafe {
        frust_llm_sys::llama_backend_init();
        let devices = frust_llm_sys::ggml_backend_dev_count();
        frust_llm_sys::llama_backend_free();
        assert!(devices > 0, "the CPU backend must be registered");
    }
}

#[test]
fn mtmd_links() {
    // SAFETY: both functions take no arguments and return plain data and a static string.
    let (params, marker) = unsafe {
        (
            frust_llm_sys::mtmd_context_params_default(),
            CStr::from_ptr(frust_llm_sys::mtmd_default_marker()),
        )
    };
    assert!(params.n_threads > 0);
    assert!(!marker.is_empty());
}

#[test]
fn bindings_match_the_submodule_headers() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut hasher = Sha256::new();
    for header in HEADERS {
        let path = root.join("llama.cpp").join(header);
        let bytes =
            fs::read(&path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
        hasher.update(bytes);
    }
    let actual = format!("{:x}", hasher.finalize());
    let recorded = include_str!("../src/HEADER_SHA256").trim();
    assert_eq!(
        actual, recorded,
        "the llama.cpp headers differ from the ones src/bindings.rs was generated from; \
         run plugins/llm/scripts/bump.sh <bTAG>"
    );
}

#[test]
fn bindings_name_the_pinned_release() {
    let bindings = include_str!("../src/bindings.rs");
    let expected = format!(
        "llama.cpp {} ({})",
        frust_llm_sys::LLAMA_CPP_TAG,
        frust_llm_sys::LLAMA_CPP_COMMIT
    );
    assert!(
        bindings
            .lines()
            .take(5)
            .any(|line| line.contains(&expected)),
        "src/bindings.rs was not generated from {expected}; \
         run plugins/llm/scripts/bump.sh <bTAG>"
    );
}
