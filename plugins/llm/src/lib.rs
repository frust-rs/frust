//! On-device language models for Frust apps, over llama.cpp.
//!
//! **Feasibility gate, API unstable.** The crate proves streamed text generation, image input,
//! output constrained by a grammar or a JSON Schema, reuse of an evaluated prompt prefix, and
//! cancel. It depends on no other Frust crate.
//!
//! [`LlmModel::load`] blocks and belongs on a background thread. A [`Session`] owns one thread
//! that owns the llama.cpp context: [`Session::generate`] returns at once and the request's sink
//! receives its [`Event`]s on that thread.
#![deny(unsafe_code)]

mod chat;
mod error;
mod estimate;
#[allow(unsafe_code)]
mod ffi;
mod image;
mod model;
mod sampling;
pub mod schema;
mod sequence;
mod session;
mod text;

pub use chat::{ChatMessage, Role};
pub use error::LlmError;
pub use estimate::{Estimate, estimate_memory};
pub use image::{IMAGE_MARKER, ImageInput};
pub use model::{GpuLayers, LlmModel, LoadOptions, ModelInfo};
pub use sampling::Sampling;
pub use schema::SchemaError;
pub use session::{
    Constraint, Event, Handle, Prompt, Request, Session, SessionOptions, Stats, StopReason,
};
