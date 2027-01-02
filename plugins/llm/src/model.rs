//! The loaded model handle, its description and its embeddings.

use std::path::Path;
use std::sync::Arc;

use crate::ffi::{Context, ContextParams, Evaluated, Model, Projector};
use crate::{ChatMessage, LlmError, chat};

/// How many of a model's layers run on the GPU. With none, `Count(0)` included, nothing does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GpuLayers {
    /// All on macOS and on iOS devices; none on the iOS Simulator and elsewhere.
    #[default]
    Auto,
    None,
    All,
    Count(u16),
}

impl GpuLayers {
    /// llama.cpp's encoding, where a negative number means all.
    fn count(self) -> i32 {
        // Measured with SmolVLM 500M and the gate prompt, January 2027, time to first token cold
        // and cached: on an iPhone 13 mini 4.3 s and 1.1 s on Metal against 53.5 s and 12.9 s on
        // the CPU; on an Apple M4 running macOS 1.2 s and 0.3 s against 5.7 s and 1.8 s. The iOS
        // Simulator's Metal cannot load the vision projector (the process traps in
        // `newBufferWithLength`), and its text output is empty where the CPU's is a story.
        let metal = cfg!(all(target_vendor = "apple", not(target_abi = "sim")));
        match self {
            GpuLayers::Auto if metal => -1,
            GpuLayers::Auto | GpuLayers::None => 0,
            GpuLayers::All => -1,
            GpuLayers::Count(count) => i32::from(count),
        }
    }
}

/// How a model is loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadOptions {
    pub gpu_layers: GpuLayers,
    /// Map the file instead of reading it, so the system can drop and reload its pages.
    pub use_mmap: bool,
}

impl Default for LoadOptions {
    fn default() -> Self {
        Self {
            gpu_layers: GpuLayers::Auto,
            use_mmap: true,
        }
    }
}

/// What a model file says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ModelInfo {
    /// For example `qwen2`.
    pub architecture: String,
    pub name: Option<String>,
    pub license: Option<String>,
    /// The context size the model was trained for.
    pub context_tokens: Option<u32>,
    pub embedding_length: Option<u32>,
    pub vocabulary: usize,
    pub has_chat_template: bool,
}

impl ModelInfo {
    fn read(model: &Model) -> Self {
        let architecture = model.metadata("general.architecture").unwrap_or_default();
        let number = |key: &str| {
            model
                .metadata(&format!("{architecture}.{key}"))
                .and_then(|value| value.parse().ok())
        };
        Self {
            name: model.metadata("general.name"),
            license: model.metadata("general.license"),
            context_tokens: number("context_length"),
            embedding_length: number("embedding_length"),
            vocabulary: model.vocab_len(),
            has_chat_template: model.chat_template().is_some(),
            architecture,
        }
    }
}

/// A loaded model. Clones share it, and it is freed with the last clone and session.
#[derive(Clone)]
pub struct LlmModel {
    inner: Arc<Model>,
    projector: Option<Arc<Projector>>,
}

impl LlmModel {
    /// Loads a GGUF file. Blocks for seconds on a large model: call it off the UI thread.
    pub fn load(path: impl AsRef<Path>, options: &LoadOptions) -> Result<Self, LlmError> {
        Model::load(
            path.as_ref(),
            options.gpu_layers.count(),
            options.use_mmap,
            false,
        )
        .map(|model| Self {
            inner: Arc::new(model),
            projector: None,
        })
    }

    /// Loads a GGUF file and the projector file (`mmproj`) published with it, so requests can hold
    /// images. Blocks like [`load`](Self::load). The projector runs on the GPU when any layer does.
    pub fn load_with_projector(
        model_path: impl AsRef<Path>,
        projector_path: impl AsRef<Path>,
        options: &LoadOptions,
    ) -> Result<Self, LlmError> {
        let mut model = Self::load(model_path, options)?;
        model.projector = Some(Arc::new(Projector::load(
            Arc::clone(&model.inner),
            projector_path.as_ref(),
            options.gpu_layers.count() != 0,
            default_threads(),
        )?));
        Ok(model)
    }

    /// Describes a GGUF file without loading its weights. Blocks while it reads the vocabulary.
    pub fn inspect(path: impl AsRef<Path>) -> Result<ModelInfo, LlmError> {
        Model::load(path.as_ref(), 0, true, true).map(|model| ModelInfo::read(&model))
    }

    /// Describes this model.
    pub fn info(&self) -> ModelInfo {
        ModelInfo::read(&self.inner)
    }

    /// One L2-normalised vector per text, pooled the way the model's metadata says or by mean.
    /// Blocks: call it off the UI thread.
    ///
    /// A text longer than the model's context is cut. Nothing is added to a text, so add the
    /// prefix a model expects yourself.
    pub fn embed(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, LlmError> {
        let limit = self
            .info()
            .context_tokens
            .map_or(DEFAULT_EMBED_TOKENS, |tokens| tokens as usize);
        let inputs = texts
            .iter()
            .map(|text| {
                let tokens = self.inner.tokenize(text, true, false)?;
                if tokens.is_empty() {
                    return Err(LlmError::EmptyPrompt);
                }
                Ok(cut(tokens, limit))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let Some(longest) = inputs.iter().map(Vec::len).max() else {
            return Ok(Vec::new());
        };
        let mut context = Context::new(
            Arc::clone(&self.inner),
            &ContextParams {
                // An encoder needs its whole input in one batch.
                tokens: longest as u32,
                batch: longest as u32,
                threads: default_threads(),
                sequences: 1,
                embeddings: true,
            },
        )?;
        inputs
            .iter()
            .map(|tokens| {
                context.clear();
                match context.evaluate(tokens, 0, true)? {
                    Evaluated::Done => context.embedding().map(normalize),
                    Evaluated::Aborted => unreachable!("nothing sets this context's abort flag"),
                }
            })
            .collect()
    }

    pub(crate) fn inner(&self) -> &Arc<Model> {
        &self.inner
    }

    pub(crate) fn projector(&self) -> Option<&Arc<Projector>> {
        self.projector.as_ref()
    }

    /// The prompt text of a conversation: the model's own template, or ChatML when the file has
    /// none or llama.cpp does not recognise it.
    pub(crate) fn render_chat(&self, messages: &[ChatMessage]) -> Result<String, LlmError> {
        if let Some(template) = self.inner.chat_template() {
            if let Some(text) = Model::apply_template(&template, messages)? {
                return Ok(text);
            }
            log::warn!("llama.cpp does not know this model's chat template; using ChatML");
        }
        Ok(chat::chatml(messages))
    }
}

/// The input limit of an embedding model whose metadata names no context size.
const DEFAULT_EMBED_TOKENS: usize = 512;

/// Half of the logical processors, which is the physical cores on most desktops, at most 8.
pub(crate) fn default_threads() -> i32 {
    let logical = std::thread::available_parallelism().map_or(2, usize::from);
    (logical / 2).clamp(1, 8) as i32
}

/// Cuts tokens to `limit`, keeping the last one: it is the end token some models pool on.
fn cut(mut tokens: Vec<i32>, limit: usize) -> Vec<i32> {
    if tokens.len() > limit
        && let Some(last) = tokens.pop()
    {
        tokens.truncate(limit.saturating_sub(1));
        tokens.push(last);
    }
    tokens
}

fn normalize(mut vector: Vec<f32>) -> Vec<f32> {
    let length = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
    if length > 0.0 {
        vector.iter_mut().for_each(|value| *value /= length);
    }
    vector
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_input_is_cut_but_keeps_its_end_token() {
        assert_eq!(cut(vec![1, 2, 3, 9], 3), [1, 2, 9]);
        assert_eq!(cut(vec![1, 2, 9], 3), [1, 2, 9]);
    }

    #[test]
    fn vectors_are_normalised() {
        assert_eq!(normalize(vec![3.0, 4.0]), [0.6, 0.8]);
        assert_eq!(normalize(vec![0.0, 0.0]), [0.0, 0.0]);
    }

    #[test]
    fn a_missing_file_reports_the_reason() {
        let Err(LlmError::Load { path, reason }) = LlmModel::inspect("/nonexistent/model.gguf")
        else {
            panic!("expected a load error");
        };
        assert_eq!(path, Path::new("/nonexistent/model.gguf"));
        assert!(reason.contains("model.gguf"), "{reason}");
    }
}
