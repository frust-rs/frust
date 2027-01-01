//! Tests that run real models on the CPU. All are ignored by default: they download the models
//! `tests/README.md` lists. Add `--nocapture` for the measurements.

mod common;
mod validate;

use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use common::{BGE_SMALL, EMBEDDING_GEMMA, INSTRUCT, STORIES, TestModel};
use frust_llm::{
    ChatMessage, Constraint, Event, Handle, LlmError, LlmModel, LoadOptions, Prompt, Request, Role,
    Sampling, Session, SessionOptions, Stats, StopReason, schema,
};
use serde_json::Value;

const SCHEMA: &str = include_str!("fixtures/tool_calls.schema.json");
const GRAMMAR: &str = include_str!("fixtures/tool_calls.gbnf");

fn load(model: &TestModel) -> LlmModel {
    LlmModel::load(model.path(), &LoadOptions::default()).expect("load the model")
}

fn session(model: &LlmModel, context_tokens: u32) -> Session {
    let options = SessionOptions {
        context_tokens,
        ..SessionOptions::default()
    };
    Session::new(model, &options).expect("start a session")
}

fn greedy(prompt: impl Into<String>, max_tokens: usize) -> Request {
    Request {
        sampling: Sampling::greedy(),
        max_tokens,
        ..Request::new(Prompt::Text(prompt.into()))
    }
}

fn start(session: &Session, request: Request) -> (Handle, Receiver<Event>) {
    let (sender, events) = mpsc::channel();
    let handle = session.generate(request, move |event| {
        let _ = sender.send(event);
    });
    (handle, events)
}

/// Collects the text and the one final event.
fn finish(events: &Receiver<Event>) -> (String, Event) {
    let mut text = String::new();
    loop {
        match events
            .recv_timeout(Duration::from_secs(300))
            .expect("a final event")
        {
            Event::Token(part) => text.push_str(&part),
            end => {
                // The sink is dropped after the final event, which closes the channel.
                assert_eq!(
                    events.recv_timeout(Duration::from_secs(5)),
                    Err(mpsc::RecvTimeoutError::Disconnected)
                );
                return (text, end);
            }
        }
    }
}

fn run(session: &Session, request: Request) -> (String, Stats) {
    match finish(&start(session, request).1) {
        (text, Event::Done(stats)) => (text, stats),
        (text, end) => panic!("ended with {end:?} after {text:?}"),
    }
}

/// A text of roughly `words` words that never repeats from the start.
fn long_text(words: usize) -> String {
    let names = [
        "Tim",
        "Lily",
        "the cat",
        "the bird",
        "Ben",
        "a big dog",
        "Mom",
    ];
    let acts = ["saw", "liked", "found", "asked", "helped"];
    let mut text = String::from("Once upon a time");
    for index in 0..words / 4 {
        text.push_str(&format!(
            " {} {} {}.",
            names[index % 7],
            acts[index % 5],
            names[(index * 3 + 1) % 7]
        ));
    }
    text
}

#[test]
#[ignore = "downloads a 1.2 MB model; run `cargo test -- --ignored`"]
fn inspect_and_info_describe_the_file() {
    let _serial = common::serial();
    let info = LlmModel::inspect(STORIES.path()).expect("inspect");
    assert_eq!(info.architecture, "llama");
    assert_eq!(info.vocabulary, 512);
    assert!(info.context_tokens.is_some());
    assert_eq!(load(&STORIES).info(), info);
}

#[test]
#[ignore = "downloads a 1.2 MB model; run `cargo test -- --ignored`"]
fn greedy_generation_is_deterministic() {
    let _serial = common::serial();
    let model = load(&STORIES);
    let first = session(&model, 512);
    let (text, stats) = run(&first, greedy("Once upon a time", 100));
    assert!(text.len() > 50, "{text:?}");
    assert!(stats.generated_tokens > 50);
    assert!(stats.time_to_first_token.is_some());
    // Once with everything reused, and once in a fresh context.
    assert_eq!(run(&first, greedy("Once upon a time", 100)).0, text);
    assert_eq!(
        run(&session(&model, 512), greedy("Once upon a time", 100)).0,
        text
    );
}

#[test]
#[ignore = "downloads a 1.2 MB model; run `cargo test -- --ignored`"]
fn cancel_after_the_first_token() {
    let _serial = common::serial();
    let model = load(&STORIES);
    let session = session(&model, 4096);
    let expected = run(&session, greedy("Once upon a time", 50)).0;
    // The grammar never completes, so only the cancel can end this early.
    let (handle, events) = start(
        &session,
        Request {
            constraint: Constraint::Grammar("root ::= [^\\x00] root".to_owned()),
            ..greedy("Once upon a time", usize::MAX)
        },
    );
    let first = events
        .recv_timeout(Duration::from_secs(30))
        .expect("a token");
    assert!(matches!(first, Event::Token(_)), "{first:?}");
    let cancelled = Instant::now();
    handle.cancel();
    assert_eq!(finish(&events).1, Event::Cancelled);
    let latency = cancelled.elapsed();
    eprintln!("stories: cancel after the first token took {latency:?}");
    assert!(latency < Duration::from_secs(2));
    assert_eq!(run(&session, greedy("Once upon a time", 50)).0, expected);
}

#[test]
#[ignore = "downloads a 1.2 MB model; run `cargo test -- --ignored`"]
fn dropping_a_session_cancels_running_and_queued_requests() {
    let _serial = common::serial();
    let model = load(&STORIES);
    let session = session(&model, 4096);
    let endless = Request {
        constraint: Constraint::Grammar("root ::= [^\\x00] root".to_owned()),
        ..greedy("Once", usize::MAX)
    };
    let running = start(&session, endless.clone()).1;
    let queued = start(&session, endless).1;
    let first = running
        .recv_timeout(Duration::from_secs(30))
        .expect("a token");
    assert!(matches!(first, Event::Token(_)), "{first:?}");
    drop(session);
    assert_eq!(finish(&running).1, Event::Cancelled);
    assert_eq!(finish(&queued), (String::new(), Event::Cancelled));
}

#[test]
#[ignore = "downloads a 1.2 MB model; run `cargo test -- --ignored`"]
fn a_panicking_sink_ends_only_its_request() {
    let _serial = common::serial();
    let model = load(&STORIES);
    let session = session(&model, 512);
    let (sender, events) = mpsc::channel();
    session.generate(greedy("Once upon a time", 50), move |event| {
        let is_token = matches!(event, Event::Token(_));
        let _ = sender.send(event);
        assert!(!is_token, "a broken sink");
    });
    let (text, end) = finish(&events);
    assert!(!text.is_empty());
    assert_eq!(end, Event::Cancelled);
    assert!(!run(&session, greedy("Once upon a time", 10)).0.is_empty());
}

#[test]
#[ignore = "downloads a 1.2 MB model; run `cargo test -- --ignored`"]
fn a_stop_string_truncates() {
    let _serial = common::serial();
    let model = load(&STORIES);
    let session = session(&model, 512);
    let full = run(&session, greedy("Once upon a time", 100)).0;
    let stop = full
        .split_whitespace()
        .nth(12)
        .expect("twelve words")
        .to_owned();
    let (text, stats) = run(
        &session,
        Request {
            stop: vec!["never in the text".to_owned(), stop.clone()],
            ..greedy("Once upon a time", 100)
        },
    );
    assert_eq!(stats.stop_reason, StopReason::StopString);
    assert_eq!(text, full[..full.find(&stop).expect("the stop string")]);
}

#[test]
#[ignore = "downloads a 1.2 MB model; run `cargo test -- --ignored`"]
fn limits_and_bad_requests_end_with_one_event() {
    let _serial = common::serial();
    let model = load(&STORIES);
    let session = session(&model, 256);
    let error = |request| match finish(&start(&session, request).1) {
        (text, Event::Error(error)) if text.is_empty() => error,
        other => panic!("expected only an error, got {other:?}"),
    };
    assert!(matches!(
        error(greedy(long_text(800), 5)),
        LlmError::PromptTooLong { context: 256, .. }
    ));
    assert!(matches!(
        error(Request {
            constraint: Constraint::Grammar("root ::= (".to_owned()),
            ..greedy("a", 5)
        }),
        LlmError::Grammar(_)
    ));
    assert!(matches!(
        error(Request {
            constraint: Constraint::Schema(serde_json::json!({"not": {}})),
            ..greedy("a", 5)
        }),
        LlmError::Schema(_)
    ));
    let mut request = greedy("a", 5);
    request.sampling.top_p = 2.0;
    assert!(matches!(error(request), LlmError::InvalidSampling { .. }));

    let endless = Request {
        constraint: Constraint::Grammar("root ::= [^\\x00] root".to_owned()),
        ..greedy("Once", usize::MAX)
    };
    assert_eq!(
        run(&session, endless).1.stop_reason,
        StopReason::ContextFull
    );
    let (text, stats) = run(&session, greedy("Once", 0));
    assert_eq!((text.as_str(), stats.generated_tokens), ("", 0));
    assert_eq!(stats.stop_reason, StopReason::MaxTokens);
    assert_eq!(run(&session, greedy("Once", 7)).1.generated_tokens, 7);
}

/// Runs two prompts with a shared start of at least 1,500 tokens.
fn check_prefix_reuse(name: &str, model: &LlmModel) {
    let shared = long_text(2000);
    let session = session(model, 8192);
    let (_, first) = run(&session, greedy(format!("{shared} Then Tim went home."), 4));
    let (text, second) = run(&session, greedy(format!("{shared} But Lily was sad."), 4));
    assert_eq!(first.reused_tokens, 0);
    assert!(first.prompt_tokens >= 1500, "{first:?}");
    assert!(second.reused_tokens >= 1400, "{second:?}");
    assert_eq!(
        second.reused_tokens + second.evaluated_tokens,
        second.prompt_tokens
    );
    assert!(second.prompt_time < first.prompt_time);
    eprintln!(
        "{name}: prompt of {} tokens took {:?}; the next reused {}, evaluated {} and took {:?}",
        first.prompt_tokens,
        first.prompt_time,
        second.reused_tokens,
        second.evaluated_tokens,
        second.prompt_time
    );
    assert!(!text.is_empty());
}

#[test]
#[ignore = "downloads a 1.2 MB model; run `cargo test -- --ignored`"]
fn a_shared_prefix_is_reused() {
    let _serial = common::serial();
    check_prefix_reuse("stories", &load(&STORIES));
}

#[test]
#[ignore = "downloads a 491 MB model; run `cargo test -- --ignored`"]
fn a_shared_prefix_is_reused_by_an_instruct_model() {
    let _serial = common::serial();
    check_prefix_reuse("instruct", &load(&INSTRUCT));
}

#[test]
#[ignore = "downloads a 491 MB model; run `cargo test -- --ignored`"]
fn cancel_during_ingestion() {
    let _serial = common::serial();
    let model = load(&INSTRUCT);
    let prompt = long_text(2400);
    let (_, full) = run(&session(&model, 8192), greedy(prompt.clone(), 1));
    assert!(full.prompt_tokens >= 2000, "{full:?}");

    let session = session(&model, 8192);
    let (handle, events) = start(&session, greedy(prompt.clone(), 1));
    std::thread::sleep(full.prompt_time / 4);
    let cancelled = Instant::now();
    handle.cancel();
    assert_eq!(finish(&events), (String::new(), Event::Cancelled));
    let latency = cancelled.elapsed();
    eprintln!(
        "instruct: ingesting {} tokens takes {:?}; a cancel took {latency:?}",
        full.prompt_tokens, full.prompt_time
    );
    assert!(latency < full.prompt_time / 4);
    // The session works again, and continues from the part that was evaluated.
    let (_, resumed) = run(&session, greedy(prompt, 1));
    assert!(resumed.reused_tokens > 0, "{resumed:?}");
    assert!(
        resumed.evaluated_tokens > full.prompt_tokens / 4,
        "{resumed:?}"
    );

    let (handle, events) = start(&session, greedy("Count from 1 to 1000: 1, 2, 3,", 1000));
    events
        .recv_timeout(Duration::from_secs(30))
        .expect("a token");
    let cancelled = Instant::now();
    handle.cancel();
    assert_eq!(finish(&events).1, Event::Cancelled);
    eprintln!(
        "instruct: cancel after the first token took {:?}",
        cancelled.elapsed()
    );
    assert!(cancelled.elapsed() < Duration::from_secs(2));
}

const TASKS: [&str; 10] = [
    "Draw a red circle at 10, 20 with radius 5.",
    "Draw a blue polygon with five corners, then undo it.",
    "Add a layer called background, make it half transparent and select layer 2.",
    "Write the text \"Hello, world\" at 0, 0 in size 12.",
    "Draw a zigzag polyline through four points.",
    "Draw a house: a rectangle for the wall, a polygon for the roof and a small door.",
    "Rotate by 45 degrees around 50, 50, then scale by 2.",
    "Hide layer 3 and delete layer 4.",
    "Clear the page and draw a green line from 0, 0 to 100, 100.",
    "Draw an ellipse and an arc, both 3 wide.",
];

fn tool_request(task: &str, seed: u32, constraint: Constraint) -> Request {
    let system = "You control a drawing app. Reply only with a JSON array of tool calls, such as \
        [{\"tool\":\"move_to\",\"x\":1,\"y\":2},{\"tool\":\"polyline\",\"points\":[[0,0],[5,5]]}]. \
        Tools: move_to, line_to, polyline, polygon, circle, ellipse, rectangle, arc, text, \
        set_color, set_width, set_opacity, rotate, scale, translate, select_layer, add_layer, \
        delete_layer, set_visible, undo, clear.";
    Request {
        prompt: Prompt::Chat(vec![
            ChatMessage::new(Role::System, system),
            ChatMessage::new(Role::User, task),
        ]),
        sampling: Sampling {
            seed,
            ..Sampling::default()
        },
        max_tokens: 4000,
        stop: Vec::new(),
        constraint,
    }
}

#[test]
#[ignore = "downloads a 491 MB model and runs for minutes; run `cargo test -- --ignored`"]
fn constrained_output_always_matches_the_schema() {
    let _serial = common::serial();
    let schema: Value = serde_json::from_str(SCHEMA).expect("the fixture is JSON");
    let model = load(&INSTRUCT);
    let session = session(&model, 8192);
    let mut calls = 0;
    for round in 0..50 {
        let task = TASKS[round % TASKS.len()];
        let request = tool_request(task, round as u32, Constraint::Schema(schema.clone()));
        let (text, stats) = run(&session, request);
        assert!(
            matches!(
                stats.stop_reason,
                StopReason::GrammarComplete | StopReason::EndOfGeneration
            ),
            "{:?}: {text}",
            stats.stop_reason
        );
        let value: Value =
            serde_json::from_str(&text).unwrap_or_else(|error| panic!("{error}: {text}"));
        validate::matches(&schema, &value).unwrap_or_else(|error| panic!("{error}: {text}"));
        calls += value.as_array().map_or(0, Vec::len);
        if round < TASKS.len() {
            eprintln!("{task}\n  {text}");
        }
    }
    eprintln!("instruct: 50 constrained generations hold {calls} tool calls");
}

#[test]
#[ignore = "downloads a 491 MB model and runs for minutes; run `cargo test -- --ignored`"]
fn grammar_overhead() {
    let _serial = common::serial();
    let schema: Value = serde_json::from_str(SCHEMA).expect("the fixture is JSON");
    let converted = schema::to_gbnf(&schema).expect("convert");
    eprintln!(
        "grammar size: written by hand {} bytes, from the schema {} bytes",
        GRAMMAR.len(),
        converted.len()
    );
    let model = load(&INSTRUCT);
    let session = session(&model, 8192);
    for (name, constraint) in [
        ("no constraint", Constraint::None),
        ("raw grammar", Constraint::Grammar(GRAMMAR.to_owned())),
        ("schema", Constraint::Schema(schema)),
    ] {
        let (mut tokens, mut time) = (0, Duration::ZERO);
        for (seed, task) in (0..).zip(TASKS.iter().chain(&TASKS)) {
            let mut request = tool_request(task, seed, constraint.clone());
            request.max_tokens = 200;
            let (_, stats) = run(&session, request);
            tokens += stats.generated_tokens;
            time += stats.generation_time;
        }
        let rate = tokens as f64 / time.as_secs_f64();
        eprintln!("instruct, {name}: {tokens} tokens at {rate:.1} tokens per second");
        assert!(rate > 0.0);
    }
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

const SENTENCES: [&str; 3] = [
    "A cat is sleeping on the sofa.",
    "The kitten naps on the couch.",
    "The central bank raised interest rates by half a point.",
];

/// Embeds two related sentences and an unrelated one and checks their similarities.
fn check_embeddings(name: &str, model: &LlmModel) {
    let started = Instant::now();
    let vectors = model.embed(&SENTENCES).expect("embed");
    let time = started.elapsed() / 3;
    let length = model.info().embedding_length.expect("an embedding length");
    for vector in &vectors {
        assert_eq!(vector.len(), length as usize);
        assert!((cosine(vector, vector) - 1.0).abs() < 1e-3);
    }
    let related = cosine(&vectors[0], &vectors[1]);
    let unrelated = [
        cosine(&vectors[0], &vectors[2]),
        cosine(&vectors[1], &vectors[2]),
    ];
    eprintln!(
        "{name}: vectors of {length}, {time:?} per sentence; related {related:.3}, \
         unrelated {unrelated:.3?}"
    );
    assert!(unrelated.iter().all(|other| related > *other));
    assert_eq!(model.embed(&SENTENCES).expect("embed again"), vectors);
}

#[test]
#[ignore = "downloads a 67 MB model; run `cargo test -- --ignored`"]
fn embeddings_place_related_sentences_closer() {
    let _serial = common::serial();
    let model = load(&BGE_SMALL);
    check_embeddings("bge-small", &model);
    assert_eq!(model.embed(&[]), Ok(Vec::new()));
    // Far beyond the model's 512 tokens: cut, not refused.
    let long = model.embed(&[&long_text(3000)]).expect("embed a long text");
    assert_eq!(long.len(), 1);
    assert_eq!(
        Session::new(&model, &SessionOptions::default()).err(),
        Some(LlmError::NotGenerative)
    );
}

#[test]
#[ignore = "downloads a 334 MB model; run `cargo test -- --ignored`"]
fn embedding_gemma_places_related_sentences_closer() {
    let _serial = common::serial();
    check_embeddings("EmbeddingGemma", &load(&EMBEDDING_GEMMA));
}
