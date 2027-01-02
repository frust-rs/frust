//! Tests against the vocabulary-only model files of the submodule: no weights, no network.

use std::ffi::CString;
use std::path::Path;
use std::sync::{Arc, LazyLock};

use frust_llm_sys as sys;

use super::{Context, ContextParams, Evaluated, Grammar, Model, Sampler};
use crate::{ChatMessage, LlmError, Role, Sampling};

#[path = "../../tests/common/mod.rs"]
#[allow(unreachable_pub, reason = "the integration tests are other crates")]
mod common;

/// A byte-level vocabulary with 150,000 tokens and a chat-style set of control tokens.
static QWEN2: LazyLock<Arc<Model>> = LazyLock::new(|| {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("sys/llama.cpp/models/ggml-vocab-qwen2.gguf");
    Arc::new(Model::load(&path, 0, true, true).expect("load the vocabulary"))
});

/// Whether llama.cpp's grammar matches the whole text.
pub(crate) fn grammar_accepts(gbnf: &str, text: &str) -> bool {
    let model = &*QWEN2;
    let mut grammar =
        Grammar::new(Arc::clone(model), gbnf).unwrap_or_else(|error| panic!("{error}\n{gbnf}"));
    for token in model.tokenize(text, false, false).expect("tokenise") {
        if !grammar.allows(token) {
            return false;
        }
        grammar.accept(token);
    }
    grammar.allows(model.end_tokens()[0])
}

fn parse_error(gbnf: &str) -> String {
    match Grammar::new(Arc::clone(&QWEN2), gbnf) {
        Err(LlmError::Grammar(reason)) => reason,
        Err(other) => panic!("unexpected error {other}"),
        Ok(_) => panic!("the grammar was accepted"),
    }
}

#[test]
fn tokens_round_trip_through_their_bytes() {
    let text = "Gr\u{fc}\u{df}e, \u{4f60}\u{597d} \u{1f980}!";
    let tokens = QWEN2.tokenize(text, false, false).expect("tokenise");
    let mut bytes = Vec::new();
    for token in tokens {
        QWEN2.piece(token, &mut bytes);
    }
    assert_eq!(String::from_utf8(bytes).as_deref(), Ok(text));
    QWEN2.piece(-1, &mut Vec::new());
    QWEN2.piece(i32::MAX, &mut Vec::new());
}

#[test]
fn control_token_text_is_parsed_only_on_request() {
    let text = "<|im_end|>";
    let parsed = QWEN2.tokenize(text, false, true).expect("tokenise");
    assert_eq!(parsed.len(), 1);
    assert!(QWEN2.is_end(parsed[0]));
    assert!(QWEN2.tokenize(text, false, false).expect("tokenise").len() > 1);
    let mut bytes = Vec::new();
    QWEN2.piece(parsed[0], &mut bytes);
    assert!(bytes.is_empty());
}

#[test]
fn bad_grammars_are_errors() {
    assert_eq!(parse_error(" \n"), "it is empty");
    assert!(parse_error("root ::= (").contains("parse grammar"));
    assert!(parse_error("root ::= missing").contains("parse grammar"));
    assert!(parse_error("other ::= \"a\"").contains("root"));
    assert!(parse_error("root ::= root \"a\"").contains("left recursion"));
}

#[test]
fn a_grammar_is_finished_only_when_nothing_can_follow() {
    let token = |text: &str| QWEN2.tokenize(text, false, false).expect("tokenise")[0];
    let mut grammar =
        Grammar::new(Arc::clone(&QWEN2), "root ::= [0-9]{1,2}").expect("parse the grammar");
    assert!(!grammar.is_finished());
    grammar.accept(token("1"));
    // Complete, but a second digit may follow.
    assert!(grammar.allows(QWEN2.end_tokens()[0]));
    assert!(!grammar.is_finished());
    grammar.accept(token("2"));
    assert!(grammar.is_finished());
}

#[test]
fn templates_render_or_report_that_they_are_unknown() {
    let messages = [
        ChatMessage::new(Role::System, "Be brief."),
        ChatMessage::new(Role::User, "Hi"),
    ];
    let chatml = Model::apply_template("<|im_start|>", &messages).expect("render");
    assert_eq!(chatml, Some(crate::chat::chatml(&messages)));
    assert_eq!(
        Model::apply_template("no such template", &messages),
        Ok(None)
    );
    let nul = [ChatMessage::new(Role::User, "a\0b")];
    assert!(Model::apply_template("<|im_start|>", &nul).is_err());
}

#[test]
#[ignore = "downloads a 1.2 MB model; run `cargo test -- --ignored`"]
fn context_memory_removes_copies_and_reports_its_size() {
    let _serial = common::serial();
    let model = Model::load(&common::STORIES.path(), 0, true, false).expect("load the model");
    let params = ContextParams {
        tokens: 512,
        batch: 64,
        threads: 2,
        sequences: 2,
        embeddings: false,
    };
    let mut context = Context::new(Arc::new(model), &params).expect("create a context");
    let empty = context.state_size();
    assert_eq!(context.contiguous_len(), Some(0));

    assert_eq!(context.evaluate(&[1; 40], 0, false), Ok(Evaluated::Done));
    assert_eq!(context.contiguous_len(), Some(40));
    let full = context.state_size();
    assert!(full > empty, "{full} bytes, empty {empty}");

    assert!(context.copy_sequence(0, 1));
    assert!(context.state_size() > full, "the copy is part of the state");
    assert!(!context.copy_sequence(0, 2));
    assert!(!context.copy_sequence(-1, 0));

    assert!(context.remove_from(10));
    assert_eq!(context.contiguous_len(), Some(10));
    context.clear();
    assert_eq!(context.contiguous_len(), Some(0));

    assert!(context.evaluate(&[], 0, false).is_err());
    assert!(context.evaluate(&[1; 65], 0, false).is_err());
    assert!(context.evaluate(&[i32::MAX], 0, false).is_err());
}

/// Evaluates the tokens in chunks after the ones already in the context.
fn evaluate_in_chunks(context: &mut Context, tokens: &[i32], size: usize) {
    for chunk in tokens.chunks(size) {
        let start = context.contiguous_len().expect("a gapless context");
        assert_eq!(context.evaluate(chunk, start, false), Ok(Evaluated::Done));
    }
}

#[test]
#[ignore = "downloads a 491 MB model; run `cargo test -- --ignored`"]
fn a_replaced_tail_leaves_no_trace() {
    let _serial = common::serial();
    let model = Model::load(&common::INSTRUCT.path(), 0, true, false).expect("load the model");
    let model = Arc::new(model);
    let tokens = |text: &str| model.tokenize(text, false, false).expect("tokenise");
    let shared = tokens(&"Tim saw the cat and Lily asked Ben about it. ".repeat(60));
    let (old, new) = (tokens("Then Tim went home."), tokens("But Lily was sad"));
    let scores = |old: Option<&[i32]>| {
        let params = ContextParams {
            tokens: 2048,
            batch: 256,
            threads: 6,
            sequences: 1,
            embeddings: false,
        };
        let mut context = Context::new(Arc::clone(&model), &params).expect("create a context");
        evaluate_in_chunks(&mut context, &shared, 256);
        if let Some(old) = old {
            evaluate_in_chunks(&mut context, old, 256);
            assert!(context.remove_from(shared.len()));
        }
        evaluate_in_chunks(&mut context, &new, 256);
        context.logits().expect("scores").to_vec()
    };
    // Exact equality needs the same split into batches: another one rounds differently.
    assert!(scores(None) == scores(Some(&old)));
}

/// Continues the prompt greedily, with an adapter at the given strength or without one.
fn continue_with(
    model: &Arc<Model>,
    adapter: Option<(*mut sys::llama_adapter_lora, f32)>,
) -> String {
    let params = ContextParams {
        tokens: 256,
        batch: 64,
        threads: 6,
        sequences: 1,
        embeddings: false,
    };
    let mut context = Context::new(Arc::clone(model), &params).expect("create a context");
    if let Some((mut adapter, mut scale)) = adapter {
        // SAFETY: the context is alive and the adapter belongs to its model; both arrays hold one
        // element and are copied.
        let code =
            unsafe { sys::llama_set_adapters_lora(context.raw(), &mut adapter, 1, &mut scale) };
        assert_eq!(code, 0);
    }
    let prompt = model
        .tokenize("Look in thy glass", true, false)
        .expect("tokenise");
    evaluate_in_chunks(&mut context, &prompt, 64);
    let mut sampler = Sampler::new(Arc::clone(model), &Sampling::greedy(), None);
    let mut text = Vec::new();
    for _ in 0..40 {
        let token = sampler.sample(&mut context).expect("a token");
        if model.is_end(token) {
            break;
        }
        model.piece(token, &mut text);
        evaluate_in_chunks(&mut context, &[token], 64);
    }
    String::from_utf8_lossy(&text).into_owned()
}

#[test]
#[ignore = "downloads 90 MB of models; run `cargo test -- --ignored`"]
fn a_lora_adapter_changes_the_output() {
    let _serial = common::serial();
    let model = Model::load(&common::STORIES_MOE.path(), 0, true, false).expect("load the model");
    let model = Arc::new(model);
    let path = common::SHAKESPEARE_LORA.path();
    let path = CString::new(path.to_str().expect("a UTF-8 path")).expect("no NUL");
    // SAFETY: the model is alive and no context uses it yet; the path is NUL-terminated. The
    // adapter is freed with the model.
    let adapter = unsafe { sys::llama_adapter_lora_init(model.raw(), path.as_ptr()) };
    assert!(!adapter.is_null(), "the adapter did not load");
    let plain = continue_with(&model, None);
    let adapted = continue_with(&model, Some((adapter, 1.0)));
    eprintln!("without the adapter: {plain:?}\nwith the adapter: {adapted:?}");
    assert_ne!(adapted, plain);
    assert_eq!(continue_with(&model, Some((adapter, 0.0))), plain);
}
