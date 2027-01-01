//! A llama.cpp context with its batch and abort flag.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use frust_llm_sys as sys;

use super::{EncodedImage, Model, with_errors};
use crate::LlmError;

/// What a context is created for.
pub(crate) struct ContextParams {
    /// Context size in tokens; llama.cpp rounds it up to a multiple of 256.
    pub(crate) tokens: u32,
    /// The most tokens one [`Context::evaluate`] call takes.
    pub(crate) batch: u32,
    pub(crate) threads: i32,
    /// Sequences the context can hold; they share its size evenly.
    pub(crate) sequences: u32,
    /// Collect embeddings, pooled the way the model's metadata says or by mean.
    pub(crate) embeddings: bool,
}

/// How an evaluation ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Evaluated {
    Done,
    /// The abort flag was set. The tokens of the call are not in the context's memory.
    Aborted,
}

/// A copy of the running state of a recurrent model, see [`Context::save`].
pub(crate) struct Checkpoint {
    data: Vec<u8>,
    positions: usize,
}

/// A reusable `llama_batch_ext`.
struct Batch(NonNull<sys::llama_batch_ext>);

/// An owned `llama_context`. It is not `Send`: one thread creates, uses and drops it.
pub(crate) struct Context {
    raw: NonNull<sys::llama_context>,
    /// `Some` until drop, which frees it before the context.
    batch: Option<Batch>,
    batch_limit: usize,
    /// The flag the abort callback reads; llama.cpp holds a pointer into this allocation.
    abort: Arc<AtomicBool>,
    model: Arc<Model>,
}

/// The sequence every token of this crate belongs to.
const SEQUENCE: i32 = 0;

/// llama.cpp polls this between graph nodes, on its compute threads.
unsafe extern "C" fn should_abort(flag: *mut c_void) -> bool {
    // SAFETY: `flag` points at the `AtomicBool` in `Context::abort`, which outlives its
    // installation: a new flag is installed before the old one is released.
    unsafe { &*flag.cast_const().cast::<AtomicBool>() }.load(Ordering::Relaxed)
}

impl Context {
    pub(crate) fn new(model: Arc<Model>, params: &ContextParams) -> Result<Self, LlmError> {
        // SAFETY: takes no arguments and returns plain data.
        let mut raw_params = unsafe { sys::llama_context_default_params() };
        raw_params.n_ctx = params.tokens;
        raw_params.n_batch = params.batch;
        raw_params.n_ubatch = params.batch;
        raw_params.n_seq_max = params.sequences;
        raw_params.n_threads = params.threads;
        raw_params.n_threads_batch = params.threads;
        if params.embeddings {
            raw_params.embeddings = true;
            let named = model
                .metadata("general.architecture")
                .and_then(|name| model.metadata(&format!("{name}.pooling_type")))
                .and_then(|value| value.parse::<i32>().ok())
                .filter(|&value| value != sys::LLAMA_POOLING_TYPE_NONE);
            raw_params.pooling_type = named.unwrap_or(sys::LLAMA_POOLING_TYPE_MEAN);
        }
        // SAFETY: the model is alive and the context keeps it so; the parameters are the defaults
        // with plain values changed. Failures return null.
        let (raw, reason) =
            with_errors(|| unsafe { sys::llama_init_from_model(model.raw(), raw_params) });
        let raw = NonNull::new(raw).ok_or(LlmError::Context(reason))?;
        // SAFETY: the context is alive; the batch is freed before it.
        let batch = unsafe { sys::llama_batch_ext_init(raw.as_ptr()) };
        let mut context = Self {
            raw,
            batch: NonNull::new(batch).map(Batch),
            batch_limit: params.batch as usize,
            abort: Arc::default(),
            model,
        };
        context.set_abort_flag(Arc::default());
        Ok(context)
    }

    /// Installs the flag that aborts an evaluation in progress.
    pub(crate) fn set_abort_flag(&mut self, flag: Arc<AtomicBool>) {
        let data = Arc::as_ptr(&flag).cast_mut().cast::<c_void>();
        // SAFETY: the context is alive and idle (`&mut self`), and `data` stays valid because
        // `self.abort` keeps the allocation until the next installation or the context's end.
        unsafe { sys::llama_set_abort_callback(self.raw.as_ptr(), Some(should_abort), data) };
        self.abort = flag;
    }

    /// Context size in tokens.
    pub(crate) fn capacity(&self) -> usize {
        // SAFETY: the context is alive.
        unsafe { sys::llama_n_ctx_seq(self.raw.as_ptr()) as usize }
    }

    /// Whether the context keeps evaluated tokens. An encoder-only model's does not.
    pub(crate) fn has_memory(&self) -> bool {
        !self.memory().is_null()
    }

    #[cfg(test)]
    pub(super) fn raw(&self) -> *mut sys::llama_context {
        self.raw.as_ptr()
    }

    fn memory(&self) -> sys::llama_memory_t {
        // SAFETY: the context is alive; the result is null or lives as long as it.
        unsafe { sys::llama_get_memory(self.raw.as_ptr()) }
    }

    /// Evaluates tokens at consecutive positions from `start`. With `outputs` every token yields
    /// one, otherwise only the last does.
    pub(crate) fn evaluate(
        &mut self,
        tokens: &[i32],
        start: usize,
        outputs: bool,
    ) -> Result<Evaluated, LlmError> {
        let failed = |code: i32, reason: &str| LlmError::Evaluate {
            code,
            reason: reason.to_owned(),
        };
        let Some(batch) = &self.batch else {
            return Err(failed(-1, "no batch could be allocated"));
        };
        if tokens.is_empty() || tokens.len() > self.batch_limit {
            return Err(failed(-1, "the batch is empty or too large"));
        }
        // SAFETY: batch and context are alive and used by this thread only. llama.cpp validates
        // tokens and indices and reports them in its return values. `position` outlives its call.
        let filled = unsafe {
            sys::llama_batch_ext_clear(batch.0.as_ptr());
            tokens.iter().enumerate().all(|(offset, &token)| {
                let index = sys::llama_batch_ext_add_token(batch.0.as_ptr(), SEQUENCE, token);
                let position = (start + offset) as i32;
                let output = outputs || offset + 1 == tokens.len();
                index >= 0
                    && sys::llama_batch_ext_set_pos(batch.0.as_ptr(), index, &position)
                    && sys::llama_batch_ext_set_output_logits(batch.0.as_ptr(), index, output)
            })
        };
        if !filled {
            return Err(failed(-1, "llama.cpp rejected a token"));
        }
        // The header asks for the encoder when a context has no memory.
        let kind = if self.has_memory() {
            sys::LLAMA_PROCESS_TYPE_DECODE
        } else {
            sys::LLAMA_PROCESS_TYPE_ENCODE
        };
        // SAFETY: as above, and the abort flag the callback reads is alive.
        let (code, reason) = with_errors(|| unsafe {
            sys::llama_process(self.raw.as_ptr(), kind, batch.0.as_ptr())
        });
        self.outcome(code, reason)
    }

    /// Evaluates an encoded image at position `start`. It yields no output to sample from.
    pub(crate) fn evaluate_image(
        &mut self,
        image: &EncodedImage<'_>,
        start: usize,
    ) -> Result<Evaluated, LlmError> {
        if image.needs_one_batch() && image.tokens() > self.batch_limit {
            return Err(LlmError::Image(format!(
                "it has {} tokens, and this model takes at most {} per image here",
                image.tokens(),
                self.batch_limit
            )));
        }
        // SAFETY: the context is alive, used by this thread only and, like the projector, created
        // from the session's model. The batch limit is its batch size and never zero.
        let (code, reason) =
            with_errors(|| unsafe { image.evaluate(self.raw, SEQUENCE, start, self.batch_limit) });
        self.outcome(code, reason)
    }

    fn outcome(&self, code: i32, reason: String) -> Result<Evaluated, LlmError> {
        match code {
            0 => Ok(Evaluated::Done),
            // An aborted encoder reports a plain error, so the flag decides too.
            2 => Ok(Evaluated::Aborted),
            _ if self.abort.load(Ordering::Relaxed) => Ok(Evaluated::Aborted),
            code => Err(LlmError::Evaluate { code, reason }),
        }
    }

    /// The scores of the last evaluated token, one per vocabulary entry.
    pub(super) fn logits(&mut self) -> Option<&[f32]> {
        // SAFETY: the context is alive. The result is null or points at one row of vocabulary
        // length, valid until the next evaluation, which needs `&mut self`.
        unsafe {
            let row = sys::llama_get_logits_ith(self.raw.as_ptr(), -1);
            (!row.is_null()).then(|| std::slice::from_raw_parts(row, self.model.vocab_len()))
        }
    }

    /// The pooled embedding of the last evaluated sequence.
    pub(crate) fn embedding(&mut self) -> Result<Vec<f32>, LlmError> {
        // SAFETY: the context is alive.
        let pooling = unsafe { sys::llama_pooling_type(self.raw.as_ptr()) };
        if pooling == sys::LLAMA_POOLING_TYPE_RANK {
            return Err(LlmError::Embedding("it ranks texts instead"));
        }
        // SAFETY: the context is alive. Outside rank pooling the result is null or a vector of the
        // model's output embedding length, copied before the next call.
        unsafe {
            let vector = sys::llama_get_embeddings_seq(self.raw.as_ptr(), SEQUENCE);
            if vector.is_null() {
                return Err(LlmError::Embedding("llama.cpp returned none"));
            }
            Ok(std::slice::from_raw_parts(vector, self.model.embedding_len()).to_vec())
        }
    }

    /// Removes the tokens from position `from` on. `false` when this kind of memory cannot drop
    /// part of a sequence; nothing is removed then.
    pub(crate) fn remove_from(&mut self, from: usize) -> bool {
        let memory = self.memory();
        // SAFETY: the memory belongs to the living context, and a null one is not passed on.
        !memory.is_null() && unsafe { sys::llama_memory_seq_rm(memory, SEQUENCE, from as i32, -1) }
    }

    /// The position after the last one in memory, when nothing before it is missing. Inside an
    /// image of a model with two-dimensional positions, it is the image's first position plus one.
    pub(crate) fn contiguous_len(&self) -> Option<usize> {
        let memory = self.memory();
        if memory.is_null() {
            return Some(0);
        }
        // SAFETY: the memory belongs to the living context.
        let (first, last) = unsafe {
            (
                sys::llama_memory_seq_pos_min(memory, SEQUENCE),
                sys::llama_memory_seq_pos_max(memory, SEQUENCE),
            )
        };
        match (first, last) {
            (-1, _) | (_, -1) => Some(0),
            // A recurrent state stands for everything before it.
            (first, last) if first == 0 || self.model.has_recurrent_state() => {
                usize::try_from(last + 1).ok()
            }
            _ => None,
        }
    }

    /// Copies the running state of a recurrent model, which is all that [`remove_from`] cannot
    /// undo. `positions` is the end of what the context holds.
    ///
    /// [`remove_from`]: Self::remove_from
    pub(crate) fn save(&mut self, positions: usize) -> Option<Checkpoint> {
        let flags = sys::LLAMA_STATE_SEQ_FLAGS_PARTIAL_ONLY;
        // SAFETY: the context is alive, and llama.cpp writes at most the buffer's length.
        unsafe {
            let size = sys::llama_state_seq_get_size_ext(self.raw.as_ptr(), SEQUENCE, flags);
            let mut data = vec![0; size];
            let written = sys::llama_state_seq_get_data_ext(
                self.raw.as_ptr(),
                data.as_mut_ptr(),
                size,
                SEQUENCE,
                flags,
            );
            (size > 0 && written == size).then_some(Checkpoint { data, positions })
        }
    }

    /// Goes back to a checkpoint of this context, whose tokens up to there must still be in memory.
    /// On `false` the memory is in no defined state: clear it.
    pub(crate) fn restore(&mut self, checkpoint: &Checkpoint) -> bool {
        let flags = sys::LLAMA_STATE_SEQ_FLAGS_PARTIAL_ONLY;
        // SAFETY: the context is alive and the data comes from it; llama.cpp checks the contents
        // and reads at most the given length.
        let read = unsafe {
            sys::llama_state_seq_set_data_ext(
                self.raw.as_ptr(),
                checkpoint.data.as_ptr(),
                checkpoint.data.len(),
                SEQUENCE,
                flags,
            )
        };
        read == checkpoint.data.len()
            && self.remove_from(checkpoint.positions)
            && self.contiguous_len() == Some(checkpoint.positions)
    }

    /// Forgets every token.
    pub(crate) fn clear(&mut self) {
        let memory = self.memory();
        if !memory.is_null() {
            // SAFETY: the memory belongs to the living context.
            unsafe { sys::llama_memory_clear(memory, false) };
        }
    }

    /// Copies a whole sequence to another one. `false` when either id is out of range, which
    /// llama.cpp would abort on.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "no session forks a sequence yet")
    )]
    pub(crate) fn copy_sequence(&mut self, from: i32, to: i32) -> bool {
        // SAFETY: the context is alive.
        let sequences = unsafe { sys::llama_n_seq_max(self.raw.as_ptr()) } as i32;
        let memory = self.memory();
        let valid = |id: i32| (0..sequences).contains(&id);
        if memory.is_null() || !valid(from) || !valid(to) {
            return false;
        }
        // SAFETY: the memory belongs to the living context, both ids are in range, and the whole
        // sequence is copied, which every memory kind supports.
        unsafe { sys::llama_memory_seq_cp(memory, from, to, -1, -1) };
        true
    }

    /// The bytes a copy of the context's state takes now.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "no session saves its state yet")
    )]
    pub(crate) fn state_size(&mut self) -> usize {
        // SAFETY: the context is alive.
        unsafe { sys::llama_state_get_size(self.raw.as_ptr()) }
    }
}

impl Drop for Batch {
    fn drop(&mut self) {
        // SAFETY: this is the only owner.
        unsafe { sys::llama_batch_ext_free(self.0.as_ptr()) }
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        drop(self.batch.take());
        // SAFETY: this is the only owner, and nothing created from the context is left.
        unsafe { sys::llama_free(self.raw.as_ptr()) }
    }
}
