//! A session: one thread that owns a context and serves generation requests in order.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::ffi::{Context, ContextParams, Evaluated, Grammar, Sampler};
use crate::model::default_threads;
use crate::text::{StopMatcher, Utf8Assembler, common_prefix};
use crate::{ChatMessage, LlmError, LlmModel, Sampling, schema};

/// The most prompt tokens evaluated in one step.
const INGEST_TOKENS: usize = 256;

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
    pub sampling: Sampling,
    pub max_tokens: usize,
    /// The output ends before the first of these. Empty strings are ignored.
    pub stop: Vec<String>,
    pub constraint: Constraint,
}

impl Request {
    /// A request with default sampling, at most 512 tokens and no constraint.
    pub fn new(prompt: Prompt) -> Self {
        Self {
            prompt,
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
    /// `reused_tokens` plus `evaluated_tokens`.
    pub prompt_tokens: usize,
    /// Prompt tokens already in the context from the previous request.
    pub reused_tokens: usize,
    /// Prompt tokens this request evaluated.
    pub evaluated_tokens: usize,
    /// Output tokens, without the end token.
    pub generated_tokens: usize,
    /// From the call to [`Session::generate`], so waiting for earlier requests counts.
    pub time_to_first_token: Option<Duration>,
    /// Evaluating the prompt.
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
/// - the new prompt differs earlier: everything from the first different token is dropped;
/// - a template or the tokeniser renders the earlier reply differently from the generated tokens;
/// - the model's memory cannot drop a tail (recurrent and some sliding-window models): all of it
///   is evaluated again;
/// - the session is dropped. Sessions do not share a prefix.
///
/// A cancelled request keeps the part that was evaluated.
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
    /// The tokens in the context's memory, from position 0.
    kept: Vec<i32>,
}

impl Engine {
    fn new(model: LlmModel, options: &SessionOptions) -> Result<Self, LlmError> {
        if model.inner().has_encoder() {
            return Err(LlmError::NotGenerative);
        }
        let context = Context::new(
            Arc::clone(model.inner()),
            &ContextParams {
                tokens: options.context_tokens.max(1),
                batch: INGEST_TOKENS as u32,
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
            kept: Vec::new(),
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
        let prompt = model.tokenize(&text, true, true)?;
        self.context.set_abort_flag(Arc::clone(cancelled));

        let started = Instant::now();
        let reused = self.keep_prefix(&prompt)?;
        for chunk in prompt[reused..].chunks(INGEST_TOKENS) {
            if is_cancelled() || self.evaluate(chunk)? == Evaluated::Aborted {
                return Ok(Outcome::Cancelled);
            }
        }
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
            if self.kept.len() >= self.context.capacity() {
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
            prompt_tokens: prompt.len(),
            reused_tokens: reused,
            evaluated_tokens: prompt.len() - reused,
            generated_tokens: generated,
            time_to_first_token: first_token,
            prompt_time,
            generation_time: generating.elapsed(),
        }))
    }

    /// Drops everything after the prefix the prompt shares with the context and returns its
    /// length. At least the prompt's last token is left to evaluate: sampling needs its output.
    fn keep_prefix(&mut self, prompt: &[i32]) -> Result<usize, LlmError> {
        let Some(last) = prompt.len().checked_sub(1) else {
            return Err(LlmError::EmptyPrompt);
        };
        if prompt.len() >= self.context.capacity() {
            return Err(LlmError::PromptTooLong {
                tokens: prompt.len(),
                context: self.context.capacity(),
            });
        }
        self.truncate(common_prefix(&self.kept, prompt).min(last));
        Ok(self.kept.len())
    }

    /// Evaluates tokens after the kept ones. When that fails or is aborted, the context holds
    /// what it held before.
    fn evaluate(&mut self, tokens: &[i32]) -> Result<Evaluated, LlmError> {
        let result = self.context.evaluate(tokens, self.kept.len(), false);
        if result == Ok(Evaluated::Done) {
            self.kept.extend_from_slice(tokens);
        } else {
            self.truncate(self.kept.len());
        }
        result
    }

    /// Makes the context hold exactly the first `length` kept tokens, or none when its memory
    /// cannot do that.
    fn truncate(&mut self, length: usize) {
        let removed = length > 0 && self.context.remove_from(length);
        if removed && self.context.contiguous_len() == Some(length) {
            self.kept.truncate(length);
        } else {
            self.context.clear();
            self.kept.clear();
        }
    }
}
