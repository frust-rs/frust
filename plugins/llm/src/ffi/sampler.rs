//! Picks tokens: a llama.cpp sampler chain and an optional grammar.

use std::ffi::CString;
use std::ptr::NonNull;
use std::sync::Arc;

use frust_llm_sys as sys;

use super::{Context, Model, with_errors};
use crate::{LlmError, Sampling};

/// An owned `llama_sampler`.
struct RawSampler(NonNull<sys::llama_sampler>);

impl RawSampler {
    fn new(raw: *mut sys::llama_sampler) -> Self {
        Self(NonNull::new(raw).expect("llama.cpp allocates a sampler"))
    }

    /// Applies the sampler to the candidates and returns the selected token, if it selects one.
    fn apply(&mut self, candidates: &mut Vec<sys::llama_token_data>) -> Option<i32> {
        let mut array = sys::llama_token_data_array {
            data: candidates.as_mut_ptr(),
            size: candidates.len(),
            selected: -1,
            sorted: false,
        };
        // SAFETY: the array describes the vector's initialised elements. Samplers reorder them in
        // place and may only lower `size`.
        unsafe { sys::llama_sampler_apply(self.0.as_ptr(), &mut array) };
        debug_assert!(array.size <= candidates.len());
        candidates.truncate(array.size);
        let selected = usize::try_from(array.selected).ok()?;
        candidates.get(selected).map(|candidate| candidate.id)
    }

    fn accept(&mut self, token: i32) {
        // SAFETY: the sampler is alive. Callers only pass tokens of the vocabulary, and to a
        // grammar only tokens it allows: it aborts the process on any other.
        unsafe { sys::llama_sampler_accept(self.0.as_ptr(), token) };
    }
}

impl Drop for RawSampler {
    fn drop(&mut self) {
        // SAFETY: this is the only owner; samplers moved into a chain are never wrapped.
        unsafe { sys::llama_sampler_free(self.0.as_ptr()) }
    }
}

/// A GBNF grammar and the position the accepted tokens have reached in it.
pub(crate) struct Grammar {
    raw: RawSampler,
    scratch: Vec<sys::llama_token_data>,
    /// The sampler reads this model's vocabulary.
    model: Arc<Model>,
}

impl Grammar {
    /// Parses a grammar whose start rule is `root`.
    pub(crate) fn new(model: Arc<Model>, gbnf: &str) -> Result<Self, LlmError> {
        if gbnf.trim().is_empty() {
            // llama.cpp reads an empty text as "no grammar".
            return Err(LlmError::Grammar("it is empty".to_owned()));
        }
        let gbnf = CString::new(gbnf)
            .map_err(|_| LlmError::Grammar("it holds a NUL character".to_owned()))?;
        // SAFETY: the vocabulary is alive and `self.model` keeps it so; both strings are
        // NUL-terminated and copied. A bad grammar returns null.
        let (raw, reason) = with_errors(|| unsafe {
            sys::llama_sampler_init_grammar(model.vocab(), gbnf.as_ptr(), c"root".as_ptr())
        });
        let raw = NonNull::new(raw).ok_or(LlmError::Grammar(reason))?;
        Ok(Self {
            raw: RawSampler(raw),
            scratch: Vec::new(),
            model,
        })
    }

    /// Whether the token can come next. An end token can when the text so far is complete.
    pub(crate) fn allows(&mut self, token: i32) -> bool {
        self.scratch.clear();
        self.scratch.push(candidate(token, 0.0));
        self.raw.apply(&mut self.scratch);
        self.scratch.first().is_some_and(is_allowed)
    }

    /// Advances by a token [`allows`](Self::allows) accepted.
    pub(crate) fn accept(&mut self, token: i32) {
        self.raw.accept(token);
    }

    /// Whether the text so far is complete and no token can extend it.
    pub(crate) fn is_finished(&mut self) -> bool {
        let model = Arc::clone(&self.model);
        if let Some(&end) = model.end_tokens().first()
            && !self.allows(end)
        {
            return false;
        }
        self.scratch.clear();
        self.scratch.extend(
            (0..model.vocab_len() as i32)
                .filter(|token| !model.is_end(*token))
                .map(|token| candidate(token, 0.0)),
        );
        exclude_control(&mut self.scratch, &model);
        self.raw.apply(&mut self.scratch);
        !self.scratch.iter().any(is_allowed)
    }
}

/// Picks the next token of a generation.
pub(crate) struct Sampler {
    chain: RawSampler,
    grammar: Option<Grammar>,
    candidates: Vec<sys::llama_token_data>,
    model: Arc<Model>,
}

impl Sampler {
    /// `sampling` must be valid, see [`Sampling::validate`].
    pub(crate) fn new(model: Arc<Model>, sampling: &Sampling, grammar: Option<Grammar>) -> Self {
        // SAFETY: the parameters are plain data, and each sampler is moved into the chain, which
        // frees it.
        let chain = unsafe {
            let chain = sys::llama_sampler_chain_init(sys::llama_sampler_chain_default_params());
            let add = |sampler| sys::llama_sampler_chain_add(chain, sampler);
            add(sys::llama_sampler_init_penalties(
                model.vocab_len() as i32,
                sampling.penalty_last_n as i32,
                sampling.repeat_penalty,
                sampling.frequency_penalty,
                sampling.presence_penalty,
            ));
            if sampling.temperature == 0.0 {
                add(sys::llama_sampler_init_greedy());
            } else {
                add(sys::llama_sampler_init_top_k(sampling.top_k as i32));
                add(sys::llama_sampler_init_top_p(sampling.top_p, 1));
                add(sys::llama_sampler_init_min_p(sampling.min_p, 1));
                add(sys::llama_sampler_init_temp(sampling.temperature));
                add(sys::llama_sampler_init_dist(sampling.seed));
            }
            chain
        };
        Self {
            chain: RawSampler::new(chain),
            grammar,
            candidates: Vec::new(),
            model,
        }
    }

    /// Picks a token from the context's last output and advances the penalties and the grammar.
    ///
    /// Checking one token against a grammar is far cheaper than masking the vocabulary, so the
    /// mask is only built when the first pick breaks the grammar.
    pub(crate) fn sample(&mut self, context: &mut Context) -> Result<i32, LlmError> {
        self.fill(context)?;
        let mut picked = self.chain.apply(&mut self.candidates);
        if let Some(grammar) = &mut self.grammar
            && !picked.is_some_and(|token| grammar.allows(token))
        {
            self.fill(context)?;
            let grammar = self.grammar.as_mut().expect("checked above");
            grammar.raw.apply(&mut self.candidates);
            self.candidates.retain(is_allowed);
            if self.candidates.is_empty() {
                return Err(LlmError::GrammarStuck);
            }
            picked = self.chain.apply(&mut self.candidates);
        }
        let token = picked.ok_or(LlmError::Evaluate {
            code: 0,
            reason: "no token could be picked".to_owned(),
        })?;
        self.chain.accept(token);
        if let Some(grammar) = &mut self.grammar {
            grammar.accept(token);
        }
        Ok(token)
    }

    /// Whether a grammar is set and nothing can extend the text. An end token must not have been
    /// picked.
    pub(crate) fn grammar_finished(&mut self) -> bool {
        self.grammar.as_mut().is_some_and(Grammar::is_finished)
    }

    fn fill(&mut self, context: &mut Context) -> Result<(), LlmError> {
        let logits = context.logits().ok_or(LlmError::NotGenerative)?;
        self.candidates.clear();
        self.candidates.extend(
            logits
                .iter()
                .enumerate()
                .map(|(token, &logit)| candidate(token as i32, logit)),
        );
        if self.grammar.is_some() {
            exclude_control(&mut self.candidates, &self.model);
        }
        Ok(())
    }
}

fn candidate(id: i32, logit: f32) -> sys::llama_token_data {
    sys::llama_token_data { id, logit, p: 0.0 }
}

/// A grammar marks a token it rejects with a score of minus infinity.
fn is_allowed(candidate: &sys::llama_token_data) -> bool {
    candidate.logit > f32::NEG_INFINITY
}

/// Rules out control tokens. The grammar would match one by its name, such as `<|im_start|>`
/// inside a string, while it adds nothing to the text. The candidates are ordered by token.
fn exclude_control(candidates: &mut [sys::llama_token_data], model: &Model) {
    for &token in model.control_tokens() {
        if let Ok(index) = candidates.binary_search_by_key(&token, |candidate| candidate.id) {
            candidates[index].logit = f32::NEG_INFINITY;
        }
    }
}
