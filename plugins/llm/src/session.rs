//! A session: one thread that owns a context and serves generation requests in order.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::ffi::{
    Checkpoint, Chunk, Context, ContextParams, Evaluated, Grammar, ImageChunk, Projector, Sampler,
};
use crate::image::RgbImage;
use crate::model::default_threads;
use crate::sequence::{Piece, Sequence};
use crate::text::{StopMatcher, Utf8Assembler};
use crate::{ChatMessage, IMAGE_MARKER, ImageInput, LlmError, LlmModel, Sampling, schema};

/// The most prompt tokens evaluated in one step.
const INGEST_TOKENS: usize = 256;

/// The batch size for a model that needs all tokens of an image in one batch. It costs memory.
const WHOLE_IMAGE_TOKENS: usize = 1024;

/// How a session's context is created.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionOptions {
    /// Context size in tokens, prompt and output together. llama.cpp rounds it up to a multiple
    /// of 256. It sets the memory use.
    pub context_tokens: u32,
    /// Compute threads. `None` is half of the logical processors, at most 8.
    pub threads: Option<u16>,
}

impl Default for SessionOptions {
    fn default() -> Self {
        Self {
            context_tokens: 4096,
            threads: None,
        }
    }
}

/// What the model continues.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prompt {
    /// Passed on as it is. The text of a control token, such as `<|im_start|>`, becomes that
    /// token.
    Text(String),
    /// Rendered with the model's chat template. Control token text inside a message becomes that
    /// token too, so filter untrusted content.
    Chat(Vec<ChatMessage>),
}

/// What the output must match.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Constraint {
    #[default]
    None,
    /// A GBNF grammar whose start rule is `root`.
    Grammar(String),
    /// A JSON Schema; see [`schema`] for the supported subset.
    Schema(serde_json::Value),
}

/// One generation.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub prompt: Prompt,
    /// The images the prompt's text refers to, in order: it holds one [`IMAGE_MARKER`] for each,
    /// and text after the last. Needs a model from
    /// [`LlmModel::load_with_projector`](crate::LlmModel::load_with_projector).
    pub images: Vec<ImageInput>,
    pub sampling: Sampling,
    pub max_tokens: usize,
    /// The output ends before the first of these. Empty strings are ignored.
    pub stop: Vec<String>,
    pub constraint: Constraint,
}

impl Request {
    /// A request with no images, default sampling, at most 512 tokens and no constraint.
    pub fn new(prompt: Prompt) -> Self {
        Self {
            prompt,
            images: Vec::new(),
            sampling: Sampling::default(),
            max_tokens: 512,
            stop: Vec::new(),
            constraint: Constraint::None,
        }
    }
}

/// What a request's sink receives: any number of `Token`s, then exactly one of the others.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// More text, never an incomplete character. One event can cover several tokens.
    Token(String),
    Done(Stats),
    Error(LlmError),
    /// The request was cancelled, its session was dropped, or its sink panicked. Text held back
    /// as a possible stop string is lost.
    Cancelled,
}

/// Why a generation ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum StopReason {
    /// The model ended its turn.
    EndOfGeneration,
    MaxTokens,
    StopString,
    /// The output is complete and the grammar allows nothing after it.
    GrammarComplete,
    /// The context is full.
    ContextFull,
}

/// Measurements of a finished generation.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Stats {
    pub stop_reason: StopReason,
    /// `reused_tokens` plus `evaluated_tokens`. All three count images too.
    pub prompt_tokens: usize,
    /// Prompt tokens already in the context from the previous request.
    pub reused_tokens: usize,
    /// Prompt tokens this request evaluated.
    pub evaluated_tokens: usize,
    /// Images in the prompt, reused ones included.
    pub images: usize,
    /// Prompt tokens that stand for images, reused ones included.
    pub image_tokens: usize,
    /// Encoding the images that were not reused, without evaluating the result. It is part of
    /// `prompt_time`. Scaling the images is in neither, only in `time_to_first_token`.
    pub image_encode_time: Duration,
    /// Output tokens, without the end token.
    pub generated_tokens: usize,
    /// From the call to [`Session::generate`], so waiting for earlier requests counts.
    pub time_to_first_token: Option<Duration>,
    /// Evaluating the prompt, and encoding its images.
    pub prompt_time: Duration,
    /// From the evaluated prompt to the end.
    pub generation_time: Duration,
}

impl Stats {
    /// Output tokens per second, without the prompt.
    pub fn tokens_per_second(&self) -> f64 {
        let seconds = self.generation_time.as_secs_f64();
        if seconds > 0.0 {
            self.generated_tokens as f64 / seconds
        } else {
            0.0
        }
    }
}

/// Cancels one request. Dropping it does nothing.
#[derive(Debug, Clone)]
pub struct Handle {
    cancelled: Arc<AtomicBool>,
}

impl Handle {
    /// Asks the request to stop and returns at once. The sink then receives
    /// [`Event::Cancelled`], unless the request ended first.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

type Sink = Box<dyn FnMut(Event) + Send>;

struct Job {
    request: Request,
    sink: Sink,
    cancelled: Arc<AtomicBool>,
    queued: Instant,
}

/// A conversation with one context. Requests run one at a time, in order.
///
/// # Prefix reuse
///
/// The context keeps the tokens of the last request, output included. The next request evaluates
/// only what follows the prefix both share, so resending a conversation with a new turn is cheap.
/// Put the changing part of a prompt last. The kept prefix shrinks or is lost when:
///
/// - the new prompt differs earlier: everything from the first different token or image is dropped.
///   Images are compared by a hash of their pixels;
/// - a template or the tokeniser renders the earlier reply differently from the generated tokens;
/// - the model's memory cannot drop a tail (recurrent, hybrid and some sliding-window models): all
///   of it is evaluated again. But recurrent and hybrid models keep the text before the first
///   image, through a saved copy of their state;
/// - the session is dropped. Sessions do not share a prefix.
///
/// A cancelled request keeps the part that was evaluated. Cancelling also stops the image encoder
/// between its steps, but not the scaling of an image before it.
pub struct Session {
    jobs: Option<Sender<Job>>,
    thread: Option<JoinHandle<()>>,
    /// The flags of unfinished requests, for cancelling them when the session is dropped.
    flags: Mutex<Vec<Weak<AtomicBool>>>,
}

impl Session {
    /// Starts the thread and creates its context. Blocks until both are ready.
    pub fn new(model: &LlmModel, options: &SessionOptions) -> Result<Self, LlmError> {
        let (jobs, queue) = mpsc::channel();
        let (ready, started) = mpsc::channel();
        let (model, options) = (model.clone(), options.clone());
        let thread = thread::Builder::new()
            .name("frust-llm".to_owned())
            .spawn(move || match Engine::new(model, &options) {
                Ok(engine) => {
                    let _ = ready.send(Ok(()));
                    engine.serve(&queue);
                }
                Err(error) => {
                    let _ = ready.send(Err(error));
                }
            })
            .map_err(|error| LlmError::Thread(error.to_string()))?;
        started
            .recv()
            .unwrap_or_else(|_| Err(LlmError::Thread("it ended while starting".to_owned())))?;
        Ok(Self {
            jobs: Some(jobs),
            thread: Some(thread),
            flags: Mutex::default(),
        })
    }

    /// Queues a request and returns at once.
    ///
    /// `sink` runs on the session's thread, between tokens: it must not block, because generation
    /// waits for it, and must not drop or call back into the session. Hand the text to your UI
    /// thread. Every problem, invalid parameters included, arrives as [`Event::Error`].
    pub fn generate(&self, request: Request, sink: impl FnMut(Event) + Send + 'static) -> Handle {
        let cancelled = Arc::new(AtomicBool::new(false));
        {
            let mut flags = self.flags.lock().unwrap_or_else(PoisonError::into_inner);
            flags.retain(|flag| flag.strong_count() > 0);
            flags.push(Arc::downgrade(&cancelled));
        }
        let job = Job {
            request,
            sink: Box::new(sink),
            cancelled: Arc::clone(&cancelled),
            queued: Instant::now(),
        };
        let sent = match &self.jobs {
            Some(jobs) => jobs.send(job).map_err(|error| error.0),
            None => Err(job),
        };
        if let Err(mut job) = sent {
            let error = LlmError::Thread("it ended early".to_owned());
            (job.sink)(Event::Error(error));
        }
        Handle { cancelled }
    }
}

/// Cancels every unfinished request and waits for the thread.
impl Drop for Session {
    fn drop(&mut self) {
        let flags = self.flags.get_mut().unwrap_or_else(PoisonError::into_inner);
        for flag in flags.iter().filter_map(Weak::upgrade) {
            flag.store(true, Ordering::Relaxed);
        }
        self.jobs = None;
        if let Some(thread) = self.thread.take()
            // A sink that owned the session runs on that thread, which cannot wait for itself.
            && thread.thread().id() != thread::current().id()
        {
            let _ = thread.join();
        }
    }
}

/// How a request ended, other than by an error.
enum Outcome {
    Done(Stats),
    Cancelled,
}

/// The state of a session's thread.
struct Engine {
    model: LlmModel,
    context: Context,
    /// What is in the context's memory.
    kept: Sequence,
    /// The state of a recurrent model before the first image, with the number of kept pieces it
    /// covers. They are all still kept.
    checkpoint: Option<(usize, Checkpoint)>,
}

/// A tokenised prompt: its pieces, and a chunk for each image piece in order.
struct Ingest<'a> {
    pieces: Sequence,
    images: Vec<ImageChunk<'a>>,
}

impl<'a> Ingest<'a> {
    fn new(chunks: impl Iterator<Item = Result<Chunk<'a>, LlmError>>) -> Result<Self, LlmError> {
        let mut ingest = Self {
            pieces: Sequence::default(),
            images: Vec::new(),
        };
        for chunk in chunks {
            match chunk? {
                Chunk::Text(tokens) => ingest.pieces.extend_tokens(tokens),
                Chunk::Image(image) => {
                    ingest.pieces.push(Piece::Image {
                        id: image.id.clone(),
                        tokens: image.tokens,
                        positions: image.positions,
                    });
                    ingest.images.push(image);
                }
            }
        }
        match ingest.pieces.pieces().last() {
            None => Err(LlmError::EmptyPrompt),
            Some(Piece::Image { .. }) => Err(LlmError::Image(
                "the prompt must have text after the last image".to_owned(),
            )),
            Some(Piece::Token(_)) => Ok(ingest),
        }
    }
}

impl Engine {
    fn new(model: LlmModel, options: &SessionOptions) -> Result<Self, LlmError> {
        if model.inner().has_encoder() {
            return Err(LlmError::NotGenerative);
        }
        let whole_images = model
            .projector()
            .is_some_and(|projector| projector.needs_whole_images());
        let batch = if whole_images {
            WHOLE_IMAGE_TOKENS
        } else {
            INGEST_TOKENS
        };
        let context = Context::new(
            Arc::clone(model.inner()),
            &ContextParams {
                tokens: options.context_tokens.max(1),
                batch: batch as u32,
                threads: options
                    .threads
                    .map_or_else(default_threads, |threads| i32::from(threads.max(1))),
                sequences: 1,
                embeddings: false,
            },
        )?;
        if !context.has_memory() {
            return Err(LlmError::NotGenerative);
        }
        Ok(Self {
            model,
            context,
            kept: Sequence::default(),
            checkpoint: None,
        })
    }

    fn serve(mut self, queue: &Receiver<Job>) {
        while let Ok(mut job) = queue.recv() {
            // A panicking sink ends its own request, not the session.
            let cancelled = Arc::clone(&job.cancelled);
            let mut emit = |event| {
                let call = AssertUnwindSafe(|| (job.sink)(event));
                if catch_unwind(call).is_err() {
                    log::error!("a generation sink panicked; its request is cancelled");
                    cancelled.store(true, Ordering::Relaxed);
                }
            };
            let end = match self.run(job.request, &job.cancelled, job.queued, &mut emit) {
                Ok(Outcome::Done(stats)) => Event::Done(stats),
                Ok(Outcome::Cancelled) => Event::Cancelled,
                Err(error) => Event::Error(error),
            };
            emit(end);
        }
    }

    fn run(
        &mut self,
        request: Request,
        cancelled: &Arc<AtomicBool>,
        queued: Instant,
        emit: &mut dyn FnMut(Event),
    ) -> Result<Outcome, LlmError> {
        let is_cancelled = || cancelled.load(Ordering::Relaxed);
        if is_cancelled() {
            return Ok(Outcome::Cancelled);
        }
        request.sampling.validate()?;
        let model = Arc::clone(self.model.inner());
        let gbnf = match &request.constraint {
            Constraint::None => None,
            Constraint::Grammar(gbnf) => Some(gbnf.clone()),
            Constraint::Schema(schema) => Some(schema::to_gbnf(schema)?),
        };
        let grammar = gbnf
            .map(|gbnf| Grammar::new(Arc::clone(&model), &gbnf))
            .transpose()?;
        let mut sampler = Sampler::new(Arc::clone(&model), &request.sampling, grammar);
        let text = match &request.prompt {
            Prompt::Text(text) => text.clone(),
            Prompt::Chat(messages) => self.model.render_chat(messages)?,
        };
        let projector = self.projector_for(&text, request.images.len())?;
        let (tokens, chunks);
        let prompt = match &projector {
            None => {
                tokens = model.tokenize(&text, true, true)?;
                Ingest::new(std::iter::once(Ok(Chunk::Text(&tokens))))?
            }
            Some(projector) => {
                let images = request.images.iter().map(RgbImage::new);
                let images = images.collect::<Result<Vec<_>, _>>()?;
                chunks = projector.tokenize(&text, &images)?;
                Ingest::new(chunks.iter())?
            }
        };
        self.context.set_abort_flag(Arc::clone(cancelled));

        let started = Instant::now();
        let reused = self.keep_prefix(&prompt.pieces)?;
        let image_encode_time = match self.ingest(&prompt, projector.as_deref(), cancelled)? {
            Some(time) => time,
            None => return Ok(Outcome::Cancelled),
        };
        let prompt_time = started.elapsed();

        let generating = Instant::now();
        let mut assembler = Utf8Assembler::default();
        let mut stops = StopMatcher::new(request.stop);
        let mut piece = Vec::new();
        let mut generated = 0;
        let mut first_token = None;
        let stop_reason = loop {
            if is_cancelled() {
                return Ok(Outcome::Cancelled);
            }
            if generated >= request.max_tokens {
                break StopReason::MaxTokens;
            }
            let token = sampler.sample(&mut self.context)?;
            first_token.get_or_insert_with(|| queued.elapsed());
            if model.is_end(token) {
                break StopReason::EndOfGeneration;
            }
            generated += 1;
            piece.clear();
            model.piece(token, &mut piece);
            let (text, stopped) = stops.push(&assembler.push(&piece));
            if !text.is_empty() {
                emit(Event::Token(text));
            }
            if stopped {
                break StopReason::StopString;
            }
            if sampler.grammar_finished() {
                break StopReason::GrammarComplete;
            }
            if self.kept.tokens() >= self.context.capacity() {
                break StopReason::ContextFull;
            }
            // The last token of a full request needs no evaluation: nothing is sampled after it.
            if generated < request.max_tokens && self.evaluate(&[token])? == Evaluated::Aborted {
                return Ok(Outcome::Cancelled);
            }
        };
        if stop_reason != StopReason::StopString {
            let (mut tail, stopped) = stops.push(&assembler.finish());
            if !stopped {
                tail.push_str(&stops.finish());
            }
            if !tail.is_empty() {
                emit(Event::Token(tail));
            }
        }
        // The sink may have panicked on the last text.
        if is_cancelled() {
            return Ok(Outcome::Cancelled);
        }
        Ok(Outcome::Done(Stats {
            stop_reason,
            prompt_tokens: prompt.pieces.tokens(),
            reused_tokens: reused,
            evaluated_tokens: prompt.pieces.tokens() - reused,
            images: request.images.len(),
            image_tokens: prompt.images.iter().map(|image| image.tokens).sum(),
            image_encode_time,
            generated_tokens: generated,
            time_to_first_token: first_token,
            prompt_time,
            generation_time: generating.elapsed(),
        }))
    }

    /// The projector for a prompt with images; `None` for one without.
    fn projector_for(&self, text: &str, images: usize) -> Result<Option<Arc<Projector>>, LlmError> {
        let markers = text.matches(IMAGE_MARKER).count();
        if markers == 0 && images == 0 {
            return Ok(None);
        }
        let projector = self.model.projector().ok_or(LlmError::NoProjector)?;
        if markers != images {
            return Err(LlmError::Image(format!(
                "the prompt has {markers} image markers, and the request {images} images"
            )));
        }
        Ok(Some(Arc::clone(projector)))
    }

    /// Drops everything after the prefix the prompt shares with the context and returns its
    /// length in tokens. At least the prompt's last token is left to evaluate: sampling needs its
    /// output.
    fn keep_prefix(&mut self, prompt: &Sequence) -> Result<usize, LlmError> {
        if prompt.tokens() >= self.context.capacity() {
            return Err(LlmError::PromptTooLong {
                tokens: prompt.tokens(),
                context: self.context.capacity(),
            });
        }
        let last = prompt.pieces().len().saturating_sub(1);
        self.truncate(self.kept.common_prefix(prompt).min(last));
        Ok(self.kept.tokens())
    }

    /// Evaluates what the prompt has after the kept pieces. Returns the time spent encoding images,
    /// or `None` when the request was cancelled.
    fn ingest(
        &mut self,
        prompt: &Ingest<'_>,
        projector: Option<&Projector>,
        cancelled: &Arc<AtomicBool>,
    ) -> Result<Option<Duration>, LlmError> {
        let pieces = prompt.pieces.pieces();
        let is_image = |piece: &Piece| matches!(piece, Piece::Image { .. });
        let mut images = prompt.images.iter();
        let mut encode_time = Duration::ZERO;
        let mut next = self.kept.pieces().len();
        for _ in pieces[..next].iter().filter(|piece| is_image(piece)) {
            images.next();
        }
        let mut tokens = Vec::with_capacity(INGEST_TOKENS);
        while next < pieces.len() {
            if cancelled.load(Ordering::Relaxed) {
                return Ok(None);
            }
            tokens.clear();
            tokens.extend(pieces[next..].iter().take(INGEST_TOKENS).map_while(
                |piece| match piece {
                    Piece::Token(token) => Some(*token),
                    Piece::Image { .. } => None,
                },
            ));
            let evaluated = if tokens.is_empty() {
                let (Some(image), Some(projector)) = (images.next(), projector) else {
                    unreachable!("every image piece has a chunk, which a projector made");
                };
                if !pieces[..next].iter().any(is_image) {
                    self.save_checkpoint();
                }
                let started = Instant::now();
                let Some(encoded) = projector.encode(image, cancelled)? else {
                    return Ok(None);
                };
                encode_time += started.elapsed();
                let result = self.context.evaluate_image(&encoded, self.kept.positions());
                let piece = pieces[next].clone();
                next += 1;
                self.settle(result, |kept| kept.push(piece))?
            } else {
                next += tokens.len();
                self.evaluate(&tokens)?
            };
            if evaluated == Evaluated::Aborted {
                return Ok(None);
            }
        }
        Ok(Some(encode_time))
    }

    /// Evaluates tokens after the kept ones. When that fails or is aborted, the context holds
    /// what it held before, or a shorter prefix when its memory cannot do that.
    fn evaluate(&mut self, tokens: &[i32]) -> Result<Evaluated, LlmError> {
        let result = self.context.evaluate(tokens, self.kept.positions(), false);
        self.settle(result, |kept| kept.extend_tokens(tokens))
    }

    /// Records what an evaluation added, or removes what an unfinished one left.
    fn settle(
        &mut self,
        result: Result<Evaluated, LlmError>,
        add: impl FnOnce(&mut Sequence),
    ) -> Result<Evaluated, LlmError> {
        if result == Ok(Evaluated::Done) {
            add(&mut self.kept);
        } else {
            self.truncate(self.kept.pieces().len());
        }
        result
    }

    /// Saves the state of a recurrent model, so a request with another image can go back to it.
    fn save_checkpoint(&mut self) {
        let length = self.kept.pieces().len();
        let saved = self.checkpoint.as_ref().map(|(length, _)| *length);
        if length > 0 && saved != Some(length) && self.model.inner().has_recurrent_state() {
            let checkpoint = self.context.save(self.kept.positions());
            self.checkpoint = checkpoint.map(|checkpoint| (length, checkpoint));
        }
    }

    /// Makes the context hold exactly the first `length` kept pieces. When its memory cannot do
    /// that, it holds those before the checkpoint, or none.
    fn truncate(&mut self, length: usize) {
        self.checkpoint.take_if(|(covered, _)| *covered > length);
        self.kept.truncate(length);
        let end = self.kept.positions();
        // Inside an image the memory may report an earlier position than its end.
        let last = self.kept.pieces().last().map_or(0, Piece::positions);
        let removed = length > 0 && self.context.remove_from(end);
        if removed
            && let Some(held) = self.context.contiguous_len()
            && (end - last + 1..=end).contains(&held)
        {
            return;
        }
        if let Some((covered, checkpoint)) = &self.checkpoint
            && self.context.restore(checkpoint)
        {
            self.kept.truncate(*covered);
            return;
        }
        self.context.clear();
        self.kept.truncate(0);
        self.checkpoint = None;
    }
}
