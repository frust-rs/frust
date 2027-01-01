//! llama.cpp's `mtmd` vision library: the projector, prompts with images, and encoded images.

use std::ffi::{CStr, CString, c_void};
use std::marker::PhantomData;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr::NonNull;
use std::slice;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use frust_llm_sys as sys;

use super::{Model, with_errors};
use crate::LlmError;
use crate::image::{IMAGE_MARKER, RgbImage};

/// Graph nodes an encoder runs between two looks at the abort flag. A vision layer has about 20.
const NODES_PER_POLL: usize = 16;

/// What the encoder's callback reads.
#[derive(Default)]
struct Watch {
    /// The abort flag of the encoding in progress.
    flag: Mutex<Option<Arc<AtomicBool>>>,
    nodes: AtomicUsize,
}

impl Watch {
    fn set(&self, flag: Option<Arc<AtomicBool>>) {
        *self.flag.lock().unwrap_or_else(PoisonError::into_inner) = flag;
    }

    fn is_aborted(&self) -> bool {
        self.flag
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Relaxed))
    }
}

/// An owned `mtmd_context`: the vision encoder and the projection into one model's input.
pub(crate) struct Projector {
    raw: NonNull<sys::mtmd_context>,
    /// mtmd holds a pointer into this allocation.
    watch: Arc<Watch>,
    /// Held while encoding, so `watch` has the flag of that one encoding.
    encoding: Mutex<()>,
    /// mtmd reads this model's vocabulary.
    _model: Arc<Model>,
}

// SAFETY: nothing in a `mtmd_context` is tied to the thread that created it.
unsafe impl Send for Projector {}
// SAFETY: upstream documents tokenising and batch encoding as thread-safe for a shared context,
// and the other functions this type calls only read it.
unsafe impl Sync for Projector {}

/// ggml asks before each node whether to stop after it, and then whether to go on.
unsafe extern "C" fn watch_node(_: *mut sys::ggml_tensor, ask: bool, data: *mut c_void) -> bool {
    // SAFETY: `data` is the `Watch` of the projector that runs the graph.
    let watch = unsafe { &*data.cast_const().cast::<Watch>() };
    let aborted = watch.is_aborted();
    if ask {
        let node = watch.nodes.fetch_add(1, Ordering::Relaxed);
        aborted || node % NODES_PER_POLL == NODES_PER_POLL - 1
    } else {
        !aborted
    }
}

impl Projector {
    /// Loads a projector file that belongs to the model, and encodes an empty image to warm up.
    pub(crate) fn load(
        model: Arc<Model>,
        path: &Path,
        use_gpu: bool,
        threads: i32,
    ) -> Result<Self, LlmError> {
        let error = |reason: String| LlmError::Load {
            path: path.to_owned(),
            reason,
        };
        let c_path = CString::new(path.as_os_str().as_bytes())
            .map_err(|_| error("the path holds a NUL byte".to_owned()))?;
        let marker = CString::new(IMAGE_MARKER).expect("the marker holds no NUL");
        let watch = Arc::<Watch>::default();
        // SAFETY: takes no arguments and returns plain data.
        let mut params = unsafe { sys::mtmd_context_params_default() };
        params.use_gpu = use_gpu;
        params.n_threads = threads;
        params.print_timings = false;
        params.media_marker = marker.as_ptr();
        params.cb_eval = Some(watch_node);
        params.cb_eval_user_data = Arc::as_ptr(&watch).cast_mut().cast();
        // SAFETY: the strings are NUL-terminated and copied, the model is loaded and kept alive by
        // the result, and so is `watch`. Failures return null.
        let (raw, reason) = with_errors(|| unsafe {
            sys::mtmd_init_from_file(c_path.as_ptr(), model.raw(), params)
        });
        let projector = Self {
            raw: NonNull::new(raw).ok_or_else(|| error(reason))?,
            watch,
            encoding: Mutex::default(),
            _model: model,
        };
        // SAFETY: the context is alive.
        if !unsafe { sys::mtmd_support_vision(projector.raw.as_ptr()) } {
            return Err(error("it has no vision encoder".to_owned()));
        }
        Ok(projector)
    }

    /// Whether the model attends to an image in both directions, which needs all of its tokens in
    /// one batch.
    pub(crate) fn needs_whole_images(&self) -> bool {
        // SAFETY: the context is alive; a null chunk stands for any image.
        unsafe { sys::mtmd_decode_use_non_causal(self.raw.as_ptr(), std::ptr::null()) }
    }

    /// Splits text with one marker per image into text and image chunks, and scales the images the
    /// way the model expects.
    pub(crate) fn tokenize(&self, text: &str, images: &[RgbImage]) -> Result<Chunks, LlmError> {
        let bitmaps: Vec<_> = images.iter().map(Bitmap::new).collect();
        let pointers: Vec<_> = bitmaps
            .iter()
            .map(|bitmap| bitmap.0.as_ptr().cast_const())
            .collect();
        let input = sys::mtmd_input_text {
            text: text.as_ptr().cast(),
            text_len: text.len(),
            add_special: true,
            parse_special: true,
        };
        // SAFETY: takes no arguments; only an allocation failure could return null.
        let chunks = unsafe { sys::mtmd_input_chunks_init() };
        let chunks = Chunks(NonNull::new(chunks).expect("mtmd allocates a chunk list"));
        // SAFETY: context, list and bitmaps are alive, and the text pointer is valid for its length.
        // Everything is copied.
        let (code, reason) = with_errors(|| unsafe {
            sys::mtmd_tokenize(
                self.raw.as_ptr(),
                chunks.0.as_ptr(),
                &input,
                pointers.as_ptr(),
                pointers.len(),
            )
        });
        if code == 0 {
            Ok(chunks)
        } else {
            Err(LlmError::Image(reason))
        }
    }

    /// Runs the encoder on one image chunk. `None` when the flag was set meanwhile. Sessions that
    /// share the projector take turns.
    pub(crate) fn encode<'a>(
        &'a self,
        chunk: &'a ImageChunk<'a>,
        abort: &Arc<AtomicBool>,
    ) -> Result<Option<EncodedImage<'a>>, LlmError> {
        let _turn = self.encoding.lock().unwrap_or_else(PoisonError::into_inner);
        // SAFETY: the context is alive and outlives the batch through its lifetime.
        let batch = unsafe { sys::mtmd_batch_init(self.raw.as_ptr()) };
        let encoded = EncodedImage {
            batch: NonNull::new(batch).expect("mtmd allocates a batch"),
            projector: self,
            chunk,
        };
        self.watch.set(Some(Arc::clone(abort)));
        // SAFETY: batch and chunk are alive, and the chunk outlives the batch.
        let (code, reason) = with_errors(|| unsafe {
            match sys::mtmd_batch_add_chunk(batch, chunk.raw.as_ptr()) {
                0 => sys::mtmd_batch_encode(batch),
                code => code,
            }
        });
        self.watch.set(None);
        // An aborted graph reports success and leaves an incomplete output.
        if abort.load(Ordering::Relaxed) {
            Ok(None)
        } else if code == 0 {
            Ok(Some(encoded))
        } else {
            Err(LlmError::Image(reason))
        }
    }
}

impl Drop for Projector {
    fn drop(&mut self) {
        // SAFETY: this is the only owner, and encoded images borrow it, so none is left.
        unsafe { sys::mtmd_free(self.raw.as_ptr()) }
    }
}

/// An owned `mtmd_bitmap`.
struct Bitmap(NonNull<sys::mtmd_bitmap>);

impl Bitmap {
    fn new(image: &RgbImage) -> Self {
        let id = CString::new(image.id.as_str()).expect("a hexadecimal id holds no NUL");
        assert_eq!(
            image.rgb.len(),
            image.width as usize * image.height as usize * 3
        );
        // SAFETY: the buffer has the length that mtmd reads for this size, checked above. It and
        // the NUL-terminated id are copied.
        unsafe {
            let raw = sys::mtmd_bitmap_init(image.width, image.height, image.rgb.as_ptr());
            let raw = NonNull::new(raw).expect("mtmd allocates a bitmap");
            sys::mtmd_bitmap_set_id(raw.as_ptr(), id.as_ptr());
            Self(raw)
        }
    }
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        // SAFETY: this is the only owner.
        unsafe { sys::mtmd_bitmap_free(self.0.as_ptr()) }
    }
}

/// An owned `mtmd_input_chunks`: a tokenised prompt.
pub(crate) struct Chunks(NonNull<sys::mtmd_input_chunks>);

/// A part of a tokenised prompt.
pub(crate) enum Chunk<'a> {
    Text(&'a [i32]),
    Image(ImageChunk<'a>),
}

/// An image, or a slice of one, that is scaled but not encoded.
pub(crate) struct ImageChunk<'a> {
    raw: NonNull<sys::mtmd_input_chunk>,
    /// The [`RgbImage::id`] it came from.
    pub(crate) id: String,
    pub(crate) tokens: usize,
    pub(crate) positions: usize,
    _chunks: PhantomData<&'a Chunks>,
}

impl Chunks {
    pub(crate) fn iter(&self) -> impl Iterator<Item = Result<Chunk<'_>, LlmError>> {
        // SAFETY: the list is alive.
        let count = unsafe { sys::mtmd_input_chunks_size(self.0.as_ptr()) };
        (0..count).map(|index| self.get(index))
    }

    fn get(&self, index: usize) -> Result<Chunk<'_>, LlmError> {
        // SAFETY: the list is alive and the index in range. Chunks, their tokens and ids belong to
        // the list, which the result borrows; the id is null or NUL-terminated.
        unsafe {
            let chunk = sys::mtmd_input_chunks_get(self.0.as_ptr(), index);
            let raw = NonNull::new(chunk.cast_mut()).expect("the index is in range");
            match sys::mtmd_input_chunk_get_type(chunk) {
                sys::MTMD_INPUT_CHUNK_TYPE_TEXT => {
                    let mut length = 0;
                    let tokens = sys::mtmd_input_chunk_get_tokens_text(chunk, &mut length);
                    Ok(Chunk::Text(if tokens.is_null() {
                        &[]
                    } else {
                        slice::from_raw_parts(tokens, length)
                    }))
                }
                sys::MTMD_INPUT_CHUNK_TYPE_IMAGE => {
                    let id = sys::mtmd_input_chunk_get_id(chunk);
                    Ok(Chunk::Image(ImageChunk {
                        raw,
                        id: if id.is_null() {
                            String::new()
                        } else {
                            CStr::from_ptr(id).to_string_lossy().into_owned()
                        },
                        tokens: sys::mtmd_input_chunk_get_n_tokens(chunk),
                        positions: sys::mtmd_input_chunk_get_n_pos(chunk).max(0) as usize,
                        _chunks: PhantomData,
                    }))
                }
                _ => Err(LlmError::Image(
                    "the projector made a chunk that is no image".to_owned(),
                )),
            }
        }
    }
}

impl Drop for Chunks {
    fn drop(&mut self) {
        // SAFETY: this is the only owner, and every chunk borrows it.
        unsafe { sys::mtmd_input_chunks_free(self.0.as_ptr()) }
    }
}

/// An owned `mtmd_batch` with the encoder's output for one chunk.
pub(crate) struct EncodedImage<'a> {
    batch: NonNull<sys::mtmd_batch>,
    projector: &'a Projector,
    chunk: &'a ImageChunk<'a>,
}

impl EncodedImage<'_> {
    pub(super) fn tokens(&self) -> usize {
        self.chunk.tokens
    }

    pub(super) fn needs_one_batch(&self) -> bool {
        // SAFETY: context and chunk are alive.
        unsafe {
            sys::mtmd_decode_use_non_causal(self.projector.raw.as_ptr(), self.chunk.raw.as_ptr())
        }
    }

    /// Evaluates the output in a context at position `start`, `batch` tokens at a time. Returns
    /// llama.cpp's code.
    ///
    /// # Safety
    ///
    /// `context` must be a living context of the projector's model that no other thread uses, with
    /// a batch size of at least `batch`, which must not be zero.
    pub(super) unsafe fn evaluate(
        &self,
        context: NonNull<sys::llama_context>,
        sequence: i32,
        start: usize,
        batch: usize,
    ) -> i32 {
        let mut end = 0;
        // SAFETY: the caller vouches for the context; the batch holds this chunk's output.
        unsafe {
            sys::mtmd_helper_decode_batch_chunk(
                self.projector.raw.as_ptr(),
                context.as_ptr(),
                self.chunk.raw.as_ptr(),
                self.batch.as_ptr(),
                start as i32,
                sequence,
                batch as i32,
                &mut end,
                None,
                std::ptr::null_mut(),
            )
        }
    }
}

impl Drop for EncodedImage<'_> {
    fn drop(&mut self) {
        // SAFETY: this is the only owner, and the context it belongs to is alive.
        unsafe { sys::mtmd_batch_free(self.batch.as_ptr()) }
    }
}
