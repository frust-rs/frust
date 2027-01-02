//! A loaded model, its metadata, tokeniser and chat template.

use std::ffi::{CStr, CString, c_char};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr::{self, NonNull};

use frust_llm_sys as sys;

use super::{init_backend, with_errors};
use crate::{ChatMessage, LlmError};

/// An owned `llama_model`.
pub(crate) struct Model {
    raw: NonNull<sys::llama_model>,
    vocab: NonNull<sys::llama_vocab>,
    /// Tokens that end a generation.
    end_tokens: Vec<i32>,
    /// Other control tokens. They have no text, and a grammar must not pick them.
    control_tokens: Vec<i32>,
}

// SAFETY: llama.cpp never changes a model after loading it. This type only calls functions that
// take it `const` or create a context from it, which upstream supports from several threads.
unsafe impl Send for Model {}
// SAFETY: as for `Send`; the tokeniser is documented as thread-safe.
unsafe impl Sync for Model {}

impl Model {
    /// Loads a GGUF file. `vocab_only` reads the metadata and the vocabulary but no weights.
    pub(crate) fn load(
        path: &Path,
        gpu_layers: i32,
        use_mmap: bool,
        vocab_only: bool,
    ) -> Result<Self, LlmError> {
        init_backend();
        let error = |reason: String| LlmError::Load {
            path: path.to_owned(),
            reason,
        };
        let c_path = CString::new(path.as_os_str().as_bytes())
            .map_err(|_| error("the path holds a NUL byte".to_owned()))?;
        // SAFETY: takes no arguments and returns plain data.
        let mut params = unsafe { sys::llama_model_default_params() };
        params.n_gpu_layers = gpu_layers;
        // With no layers on the GPU, llama.cpp still sends it the large batches of CPU layers
        // whose weights are in host memory. An empty device list keeps the GPU out altogether.
        let mut no_devices = [ptr::null_mut()];
        if gpu_layers == 0 {
            params.devices = no_devices.as_mut_ptr();
        }
        params.load_mode = if use_mmap {
            sys::LLAMA_LOAD_MODE_MMAP
        } else {
            sys::LLAMA_LOAD_MODE_NONE
        };
        params.vocab_only = vocab_only;
        // SAFETY: the path is NUL-terminated and outlives the call, and the parameters are the
        // defaults with plain values changed. Failures return null.
        let (raw, reason) =
            with_errors(|| unsafe { sys::llama_model_load_from_file(c_path.as_ptr(), params) });
        let raw = NonNull::new(raw).ok_or_else(|| error(reason))?;
        // SAFETY: the model is loaded; its vocabulary lives exactly as long as it does.
        let vocab = unsafe { sys::llama_model_get_vocab(raw.as_ptr()) };
        let mut model = Self {
            raw,
            vocab: NonNull::new(vocab.cast_mut()).expect("a loaded model has a vocabulary object"),
            end_tokens: Vec::new(),
            control_tokens: Vec::new(),
        };
        for token in 0..model.vocab_len() as i32 {
            // SAFETY: the vocabulary is alive and the token is in its range.
            let (end, control) = unsafe {
                (
                    sys::llama_vocab_is_eog(model.vocab(), token),
                    sys::llama_vocab_is_control(model.vocab(), token),
                )
            };
            if end {
                model.end_tokens.push(token);
            } else if control {
                model.control_tokens.push(token);
            }
        }
        Ok(model)
    }

    pub(super) fn raw(&self) -> *mut sys::llama_model {
        self.raw.as_ptr()
    }

    pub(super) fn vocab(&self) -> *const sys::llama_vocab {
        self.vocab.as_ptr()
    }

    pub(super) fn end_tokens(&self) -> &[i32] {
        &self.end_tokens
    }

    pub(super) fn control_tokens(&self) -> &[i32] {
        &self.control_tokens
    }

    pub(crate) fn is_end(&self, token: i32) -> bool {
        self.end_tokens.binary_search(&token).is_ok()
    }

    pub(crate) fn vocab_len(&self) -> usize {
        // SAFETY: the vocabulary is alive.
        unsafe { sys::llama_vocab_n_tokens(self.vocab()) }.max(0) as usize
    }

    /// The length of an embedding vector; `0` for a vocabulary-only model.
    pub(crate) fn embedding_len(&self) -> usize {
        // SAFETY: the model is alive.
        unsafe { sys::llama_model_n_embd_out(self.raw()) }.max(0) as usize
    }

    /// Whether the model needs its encoder run before its decoder, which this crate does not do.
    pub(crate) fn has_encoder(&self) -> bool {
        // SAFETY: the model is alive.
        unsafe { sys::llama_model_has_encoder(self.raw()) }
    }

    /// Whether some layers keep one running state instead of every token. Such a state cannot drop
    /// its last tokens.
    pub(crate) fn has_recurrent_state(&self) -> bool {
        // SAFETY: the model is alive.
        unsafe {
            sys::llama_model_is_recurrent(self.raw()) || sys::llama_model_is_hybrid(self.raw())
        }
    }

    /// A scalar metadata value as text.
    pub(crate) fn metadata(&self, key: &str) -> Option<String> {
        let key = CString::new(key).ok()?;
        let mut buffer = vec![0u8; 256];
        loop {
            // SAFETY: the key is NUL-terminated, and llama.cpp writes at most the given size,
            // the terminator included.
            let length = unsafe {
                sys::llama_model_meta_val_str(
                    self.raw(),
                    key.as_ptr(),
                    buffer.as_mut_ptr().cast(),
                    buffer.len(),
                )
            };
            let length = usize::try_from(length).ok()?;
            if length < buffer.len() {
                buffer.truncate(length);
                return Some(String::from_utf8_lossy(&buffer).into_owned());
            }
            buffer.resize(length + 1, 0);
        }
    }

    pub(crate) fn chat_template(&self) -> Option<String> {
        // SAFETY: a null name asks for the default template. The result is null or a
        // NUL-terminated string the model owns, copied before this returns.
        unsafe {
            let template = sys::llama_model_chat_template(self.raw(), ptr::null());
            (!template.is_null()).then(|| CStr::from_ptr(template).to_string_lossy().into_owned())
        }
    }

    /// Renders a conversation with a template llama.cpp recognises, ending with the start of the
    /// assistant's turn. `None` when it does not recognise it.
    pub(crate) fn apply_template(
        template: &str,
        messages: &[ChatMessage],
    ) -> Result<Option<String>, LlmError> {
        let c_string = |text: &str| {
            CString::new(text).map_err(|_| LlmError::Tokenize("it holds a NUL character"))
        };
        let template = c_string(template)?;
        let texts = messages
            .iter()
            .map(|message| {
                Ok((
                    c_string(message.role.as_str())?,
                    c_string(&message.content)?,
                ))
            })
            .collect::<Result<Vec<_>, LlmError>>()?;
        let chat: Vec<_> = texts
            .iter()
            .map(|(role, content)| sys::llama_chat_message {
                role: role.as_ptr(),
                content: content.as_ptr(),
            })
            .collect();
        let mut buffer: Vec<u8> = Vec::new();
        loop {
            let capacity = i32::try_from(buffer.len())
                .map_err(|_| LlmError::Tokenize("the conversation is too long"))?;
            // SAFETY: every string is NUL-terminated and outlives the call, `chat` holds the given
            // number of messages, and llama.cpp writes at most `capacity` bytes.
            let length = unsafe {
                sys::llama_chat_apply_template(
                    template.as_ptr(),
                    chat.as_ptr(),
                    chat.len(),
                    true,
                    buffer.as_mut_ptr().cast(),
                    capacity,
                )
            };
            let Ok(length) = usize::try_from(length) else {
                return Ok(None);
            };
            if length <= buffer.len() {
                buffer.truncate(length);
                return Ok(Some(String::from_utf8_lossy(&buffer).into_owned()));
            }
            buffer.resize(length, 0);
        }
    }

    /// Splits text into tokens. `add_special` adds the start and end tokens the model asks for;
    /// `parse_special` turns the text of a control token into that token.
    pub(crate) fn tokenize(
        &self,
        text: &str,
        add_special: bool,
        parse_special: bool,
    ) -> Result<Vec<i32>, LlmError> {
        // SAFETY: the vocabulary is alive.
        if unsafe { sys::llama_vocab_type(self.vocab()) } == sys::LLAMA_VOCAB_TYPE_NONE {
            return Err(LlmError::Tokenize("the model has no tokeniser"));
        }
        let too_long = || LlmError::Tokenize("it is too long");
        let length = i32::try_from(text.len()).map_err(|_| too_long())?;
        // One token per byte, plus a start and an end token, covers nearly every text.
        let mut tokens = vec![0i32; text.len() + 2];
        loop {
            let capacity = i32::try_from(tokens.len()).map_err(|_| too_long())?;
            // SAFETY: the text pointer is valid for `length` bytes, and llama.cpp writes at most
            // `capacity` tokens.
            let count = unsafe {
                sys::llama_tokenize(
                    self.vocab(),
                    text.as_ptr().cast(),
                    length,
                    tokens.as_mut_ptr(),
                    capacity,
                    add_special,
                    parse_special,
                )
            };
            if count == i32::MIN {
                return Err(too_long());
            }
            let needed = count.unsigned_abs() as usize;
            if count >= 0 {
                tokens.truncate(needed);
                return Ok(tokens);
            }
            tokens.resize(needed, 0);
        }
    }

    /// Appends a token's bytes, which may be part of a character. Control tokens have none.
    pub(crate) fn piece(&self, token: i32, out: &mut Vec<u8>) {
        if usize::try_from(token).map_or(true, |token| token >= self.vocab_len()) {
            return;
        }
        let mut buffer = vec![0u8; 64];
        loop {
            // SAFETY: the token is in range, and llama.cpp writes at most the given length.
            let count = unsafe {
                sys::llama_token_to_piece(
                    self.vocab(),
                    token,
                    buffer.as_mut_ptr().cast::<c_char>(),
                    buffer.len() as i32,
                    0,
                    false,
                )
            };
            let length = count.unsigned_abs() as usize;
            if count >= 0 {
                out.extend_from_slice(&buffer[..length]);
                return;
            }
            buffer.resize(length, 0);
        }
    }
}

impl Drop for Model {
    fn drop(&mut self) {
        // SAFETY: this is the only owner, and contexts and samplers hold an `Arc` of it, so none
        // is left.
        unsafe { sys::llama_model_free(self.raw()) }
    }
}
