//! The crate's error type.

use std::path::PathBuf;

use crate::schema::SchemaError;

/// Why loading, generating or embedding failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum LlmError {
    /// llama.cpp could not load the file. `reason` is its own error text.
    #[error("cannot load the model {}: {reason}", path.display())]
    Load { path: PathBuf, reason: String },
    /// llama.cpp could not create a context.
    #[error("cannot create a context: {0}")]
    Context(String),
    /// The model has no decoder this crate can drive, such as an embedding model.
    #[error("the model cannot generate text")]
    NotGenerative,
    /// A text holds a NUL character or is longer than llama.cpp accepts.
    #[error("the text cannot be tokenised: {0}")]
    Tokenize(&'static str),
    /// The prompt has no tokens.
    #[error("the prompt is empty")]
    EmptyPrompt,
    /// The prompt leaves no room for output.
    #[error("the prompt has {tokens} tokens, and the context holds {context}")]
    PromptTooLong { tokens: usize, context: usize },
    /// A sampling parameter is out of range.
    #[error("invalid sampling parameter `{parameter}`: {reason}")]
    InvalidSampling {
        parameter: &'static str,
        reason: &'static str,
    },
    /// llama.cpp rejected the GBNF grammar. It prints the position to stderr, not to the log.
    #[error("llama.cpp rejected the grammar: {0}")]
    Grammar(String),
    /// No token of the vocabulary can continue the grammar.
    #[error("no token can continue the grammar")]
    GrammarStuck,
    /// The JSON Schema cannot be converted to a grammar.
    #[error(transparent)]
    Schema(#[from] SchemaError),
    /// llama.cpp failed while evaluating tokens; `code` is its return value.
    #[error("evaluation failed with code {code}: {reason}")]
    Evaluate { code: i32, reason: String },
    /// The model yields no embedding vector.
    #[error("the model yields no embedding: {0}")]
    Embedding(&'static str),
    /// The request has images or image markers, and the model was loaded without a projector.
    #[error("the model was loaded without a projector, so it takes no images")]
    NoProjector,
    /// An image is invalid, does not match the markers in the prompt, or could not be encoded.
    #[error("invalid image input: {0}")]
    Image(String),
    /// The session's thread could not start or is gone.
    #[error("the session thread is not running: {0}")]
    Thread(String),
}
