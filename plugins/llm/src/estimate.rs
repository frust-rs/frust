//! A memory estimate from file sizes and the context size, made without loading the weights.

use std::path::{Path, PathBuf};

use crate::LlmError;
use crate::ffi::Model;

/// Compute buffers, vocabulary and everything else outside the files and the cache. A round figure:
/// with the vision encoder, two small models took 130 to 300 MiB.
const TEXT_WORK_BYTES: u64 = 200 << 20;
/// The same for a vision encoder.
const IMAGE_WORK_BYTES: u64 = 100 << 20;

/// What a model is expected to take in memory, in bytes. **An estimate, not a limit.**
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Estimate {
    /// The model file's size. A mapped file counts only as far as its pages are resident.
    pub model: u64,
    /// The projector file's size.
    pub projector: u64,
    /// The cache of one session.
    pub context: u64,
    /// Work buffers, a fixed allowance.
    pub work: u64,
}

impl Estimate {
    pub fn total(&self) -> u64 {
        self.model + self.projector + self.context + self.work
    }
}

/// Estimates the peak memory of a model with one session of `n_ctx` tokens, so an app can refuse
/// before loading. Blocks while it reads the model's metadata and vocabulary.
///
/// The total is the size of both files, plus the cache, plus a fixed allowance for work buffers.
/// The cache is `n_ctx * layers * key_value_heads * (key_length + value_length) * 2` bytes, with
/// `n_ctx` rounded up to a multiple of 256: llama.cpp keeps 16-bit values. It is too high for a
/// model where some layers keep a running state or a short window instead.
///
/// Weights count once. On a CPU, llama.cpp copies those of some formats, such as 4-bit ones, into a
/// faster layout. The system can drop the mapped originals then, but may show both as resident.
pub fn estimate_memory(
    model_path: impl AsRef<Path>,
    projector_path: Option<&Path>,
    n_ctx: u32,
) -> Result<Estimate, LlmError> {
    let path = model_path.as_ref();
    let shape = CacheShape::read(&Model::load(path, 0, true, true)?);
    Ok(Estimate {
        model: file_size(path)?,
        projector: projector_path.map_or(Ok(0), file_size)?,
        context: shape.bytes(n_ctx),
        work: TEXT_WORK_BYTES + projector_path.map_or(0, |_| IMAGE_WORK_BYTES),
    })
}

fn file_size(path: &Path) -> Result<u64, LlmError> {
    std::fs::metadata(path)
        .map(|data| data.len())
        .map_err(|error| LlmError::Load {
            path: PathBuf::from(path),
            reason: error.to_string(),
        })
}

/// The metadata that sets the size of an attention cache.
struct CacheShape {
    layers: u64,
    /// Key and value heads per layer.
    heads: u64,
    /// Key plus value length of one head.
    length: u64,
}

impl CacheShape {
    fn read(model: &Model) -> Self {
        let architecture = model.metadata("general.architecture").unwrap_or_default();
        let number = |key: &str| {
            model
                .metadata(&format!("{architecture}.{key}"))
                .and_then(|value| value.parse::<u64>().ok())
        };
        let heads = number("attention.head_count").unwrap_or(1).max(1);
        let length = number("embedding_length").unwrap_or(0) / heads;
        Self {
            layers: number("block_count").unwrap_or(0),
            heads: number("attention.head_count_kv").unwrap_or(heads),
            length: number("attention.key_length").unwrap_or(length)
                + number("attention.value_length").unwrap_or(length),
        }
    }

    fn bytes(&self, n_ctx: u32) -> u64 {
        u64::from(n_ctx).next_multiple_of(256) * self.layers * self.heads * self.length * 2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cache_follows_the_context_size() {
        // Qwen2.5 0.5B: 24 layers, 2 key and value heads of 64 values each.
        let shape = CacheShape {
            layers: 24,
            heads: 2,
            length: 128,
        };
        assert_eq!(shape.bytes(8192), 96 << 20);
        assert_eq!(shape.bytes(1), shape.bytes(256));
    }

    #[test]
    fn a_missing_file_is_an_error() {
        let missing = Path::new("/nonexistent/model.gguf");
        assert!(estimate_memory(missing, None, 1).is_err());
        assert!(file_size(missing).is_err());
    }
}
