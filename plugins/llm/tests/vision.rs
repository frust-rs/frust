//! Image input with real models on the CPU. The model tests are ignored by default: they download
//! the models `tests/README.md` lists. Add `--nocapture` for the measurements.

mod common;
mod support;
mod validate;

use std::time::{Duration, Instant};

use common::{QWEN35, QWEN35_PROJECTOR, TestModel, VISION, VISION_PROJECTOR};
use frust_llm::{
    ChatMessage, Constraint, Event, IMAGE_MARKER, ImageInput, LlmError, LlmModel, LoadOptions,
    Prompt, Request, Role, Sampling, Stats, StopReason, estimate_memory,
};
use serde_json::{Value, json};
use support::gate;
use support::images::{BLUE, RED, Shape, picture, square_and_circle};
use support::{finish, run, session, start};

fn load(model: &TestModel, projector: &TestModel) -> LlmModel {
    LlmModel::load_with_projector(model.path(), projector.path(), &LoadOptions::default())
        .expect("load the model and its projector")
}

/// A greedy request with one user message. The images go where the question has a marker.
fn ask(question: &str, images: Vec<ImageInput>, max_tokens: usize) -> Request {
    Request {
        images,
        sampling: Sampling::greedy(),
        max_tokens,
        ..Request::new(Prompt::Chat(vec![ChatMessage::new(Role::User, question)]))
    }
}

/// A large shape in the middle of a small picture.
fn single(shape: Shape, color: [u8; 3]) -> ImageInput {
    picture(512, &[(shape, color, [0.5, 0.5], 0.3)])
}

fn mentions(text: &str, words: &[&str]) -> bool {
    let text = text.to_lowercase();
    words.iter().any(|word| text.contains(word))
}

fn describe() -> Request {
    let question = format!("{IMAGE_MARKER}Describe this image.");
    ask(&question, vec![square_and_circle(512)], 80)
}

#[test]
#[ignore = "downloads 546 MB of models; run `cargo test -- --ignored`"]
fn an_image_from_memory_is_described() {
    let _serial = common::serial();
    let model = load(&VISION, &VISION_PROJECTOR);
    let (text, stats) = run(&session(&model, 4096), describe());
    eprintln!("SmolVLM: {text:?}\n  {stats:?}");
    assert!(mentions(&text, &["red", "black"]), "{text}");
    assert!(
        mentions(&text, &["square", "rectangle", "circle"]),
        "{text}"
    );
    assert_eq!(stats.images, 1);
    assert!(stats.image_tokens > 0 && stats.image_tokens < stats.prompt_tokens);
    assert!(stats.image_encode_time > Duration::ZERO);
    assert!(stats.image_encode_time < stats.prompt_time);
}

#[test]
#[ignore = "downloads 546 MB of models; run `cargo test -- --ignored`"]
fn two_images_in_one_request_are_both_described() {
    let _serial = common::serial();
    let model = load(&VISION, &VISION_PROJECTOR);
    let question = format!("{IMAGE_MARKER}{IMAGE_MARKER}Describe both images.");
    let images = vec![single(Shape::Square, RED), single(Shape::Circle, BLUE)];
    let (text, stats) = run(&session(&model, 4096), ask(&question, images, 100));
    eprintln!("SmolVLM, two images: {text:?}\n  {stats:?}");
    assert!(
        mentions(&text, &["red"]) && mentions(&text, &["blue"]),
        "{text}"
    );
    assert_eq!(stats.images, 2);
}

#[test]
#[ignore = "downloads 546 MB of models; run `cargo test -- --ignored`"]
fn constrained_answers_about_an_image_match_the_schema() {
    let _serial = common::serial();
    let model = load(&VISION, &VISION_PROJECTOR);
    let session = session(&model, 4096);
    let schema = json!({
        "type": "object",
        "properties": {
            "dominant_color": {"enum": ["red", "green", "blue", "black"]},
            "shapes": {
                "type": "array",
                "items": {"enum": ["square", "circle", "triangle", "star"]},
                "minItems": 1,
                "maxItems": 4
            }
        },
        "required": ["dominant_color", "shapes"],
        "additionalProperties": false
    });
    let question = format!(
        "{IMAGE_MARKER}Which color is most common apart from white, and which shapes are there? \
         Answer as JSON with the members dominant_color and shapes."
    );
    let mut red = 0;
    for seed in 0..20 {
        let (text, stats) = run(
            &session,
            Request {
                sampling: Sampling {
                    seed,
                    ..Sampling::default()
                },
                constraint: Constraint::Schema(schema.clone()),
                ..ask(&question, vec![square_and_circle(512)], 200)
            },
        );
        assert_ne!(stats.stop_reason, StopReason::MaxTokens, "{text}");
        let value: Value =
            serde_json::from_str(&text).unwrap_or_else(|error| panic!("{error}: {text}"));
        validate::matches(&schema, &value).unwrap_or_else(|error| panic!("{error}: {text}"));
        red += usize::from(value["dominant_color"] == "red");
        if seed < 3 {
            eprintln!("SmolVLM, constrained: {text}");
        }
    }
    eprintln!("SmolVLM: 20 of 20 answers match the schema, {red} name red");
}

#[test]
#[ignore = "downloads 546 MB of models; run `cargo test -- --ignored`"]
fn cancel_during_encoding_and_during_generation() {
    let _serial = common::serial();
    let model = load(&VISION, &VISION_PROJECTOR);
    let session = session(&model, 4096);
    let (expected, full) = run(&session, describe());
    // Another question first, so the image is encoded again.
    run(&session, ask("Hello", Vec::new(), 1));

    // At an eighth the first slice is being encoded, and at five eighths the second.
    for part in [1, 5] {
        let (handle, events) = start(&session, describe());
        std::thread::sleep(full.image_encode_time * part / 8);
        let cancelled = Instant::now();
        handle.cancel();
        assert_eq!(finish(&events), (String::new(), Event::Cancelled));
        let latency = cancelled.elapsed();
        eprintln!(
            "SmolVLM: encoding takes {:?}; a cancel at {part}/8 took {latency:?}",
            full.image_encode_time
        );
        assert!(latency < full.image_encode_time / 8);
        run(&session, ask("Hello", Vec::new(), 1));
    }
    assert_eq!(run(&session, describe()).0, expected);

    let (handle, events) = start(
        &session,
        Request {
            constraint: Constraint::Grammar("root ::= [^\\x00] root".to_owned()),
            max_tokens: usize::MAX,
            ..describe()
        },
    );
    let first = events
        .recv_timeout(Duration::from_secs(60))
        .expect("a token");
    assert!(matches!(first, Event::Token(_)), "{first:?}");
    handle.cancel();
    assert_eq!(finish(&events).1, Event::Cancelled);
    assert_eq!(run(&session, describe()).0, expected);
}

#[test]
#[ignore = "downloads 546 MB of models; run `cargo test -- --ignored`"]
fn a_prefix_is_reused_up_to_the_first_different_image() {
    let _serial = common::serial();
    let model = load(&VISION, &VISION_PROJECTOR);
    let session = session(&model, 4096);
    let rules = "Answer in one short sentence. ".repeat(20);
    let request = |images: &[ImageInput], question: &str| {
        let markers = IMAGE_MARKER.repeat(images.len());
        ask(&format!("{rules}{markers}{question}"), images.to_vec(), 20)
    };
    let (red, blue) = (single(Shape::Square, RED), single(Shape::Circle, BLUE));

    let (_, first) = run(&session, request(std::slice::from_ref(&red), "What is it?"));
    assert_eq!(first.reused_tokens, 0);
    let text_tokens = first.prompt_tokens - first.image_tokens;
    assert!(text_tokens > 100);

    let (text, same) = run(
        &session,
        request(std::slice::from_ref(&red), "Which color?"),
    );
    assert!(mentions(&text, &["red"]), "{text}");
    assert!(same.reused_tokens > first.image_tokens + 100, "{same:?}");
    assert_eq!(same.image_encode_time, Duration::ZERO);

    let (_, added) = run(&session, request(&[red, blue.clone()], "What are they?"));
    assert!(added.reused_tokens > first.image_tokens + 100, "{added:?}");
    assert!(added.image_encode_time > Duration::ZERO);

    let (text, other) = run(&session, request(&[blue], "Which color?"));
    assert!(mentions(&text, &["blue"]), "{text}");
    assert!(
        (100..text_tokens).contains(&other.reused_tokens),
        "only the text before the image: {other:?}"
    );
}

#[test]
#[ignore = "downloads 546 MB of models; run `cargo test -- --ignored`"]
fn bad_image_requests_are_errors() {
    let _serial = common::serial();
    let model = load(&VISION, &VISION_PROJECTOR);
    let with_projector = session(&model, 1024);
    let error = |request| match finish(&start(&with_projector, request).1) {
        (text, Event::Error(error)) if text.is_empty() => error,
        other => panic!("expected only an error, got {other:?}"),
    };
    let image = || single(Shape::Square, RED);
    let marked = format!("{IMAGE_MARKER}What is it?");
    let mut short = image();
    short.rgba.pop();
    for request in [
        ask(&marked, Vec::new(), 5),
        ask(&marked, vec![image(), image()], 5),
        ask("What is it?", vec![image()], 5),
        ask(&marked, vec![short], 5),
    ] {
        assert!(matches!(error(request), LlmError::Image(_)));
    }

    let model = LlmModel::load(VISION.path(), &LoadOptions::default()).expect("load the model");
    let (_, end) = finish(&start(&session(&model, 1024), describe()).1);
    assert_eq!(end, Event::Error(LlmError::NoProjector));

    let options = LoadOptions::default();
    let wrong = LlmModel::load_with_projector(VISION.path(), VISION.path(), &options);
    assert!(matches!(wrong, Err(LlmError::Load { path, .. }) if path == VISION.path()));
}

#[test]
#[ignore = "downloads 546 MB of models; run `cargo test -- --ignored`"]
fn the_gate_prompt_reuses_its_instruction() {
    let _serial = common::serial();
    let (cold, cached) = run_gate("SmolVLM", &VISION, &VISION_PROJECTOR);
    assert_eq!(cold.reused_tokens, 0);
    assert!((2800..3200).contains(&cold.prompt_tokens), "{cold:?}");
    assert!(cached.reused_tokens > 2700, "{cached:?}");
    assert!(cached.prompt_time < cold.prompt_time);
}

/// The model family the gate asks about. It is a hybrid: most layers keep a running state, so its
/// prefix survives only through the saved copy.
#[test]
#[ignore = "downloads 679 MB of models; run `cargo test -- --ignored`"]
fn qwen35_sees_images_and_reuses_the_instruction() {
    let _serial = common::serial();
    let model = load(&QWEN35, &QWEN35_PROJECTOR);
    let (text, stats) = run(&session(&model, 4096), describe());
    eprintln!("Qwen3.5: {text:?}\n  {stats:?}");
    assert!(
        mentions(&text, &["red"]) && mentions(&text, &["circle"]),
        "{text}"
    );

    // A prompt that continues the last one needs no saved copy.
    let text_only = session(&model, 1024);
    let count = |text: String| Request {
        sampling: Sampling::greedy(),
        max_tokens: 4,
        ..Request::new(Prompt::Text(text))
    };
    let (more, first) = run(&text_only, count("1, 2, 3,".to_owned()));
    let (_, next) = run(&text_only, count(format!("1, 2, 3,{more} and then")));
    assert!(next.reused_tokens >= first.prompt_tokens, "{next:?}");
    drop((text_only, model));
    let (cold, cached) = run_gate("Qwen3.5", &QWEN35, &QWEN35_PROJECTOR);
    assert_eq!(cold.reused_tokens, 0);
    assert!(cached.reused_tokens > 2700, "{cached:?}");
}

/// Times the gate requests: cold, with another photo behind the cached instruction, and with a
/// second image. Returns the first two. Also checks that reuse does not change the answer.
fn run_gate(name: &str, model: &TestModel, projector: &TestModel) -> (Stats, Stats) {
    let estimate = estimate_memory(model.path(), Some(&projector.path()), gate::CONTEXT_TOKENS)
        .expect("estimate the memory");
    let loaded = load(model, projector);
    let session = session(&loaded, gate::CONTEXT_TOKENS);
    let schema = gate::schema();
    let mut answers = Vec::new();
    let [cold, cached, _] = [
        ("cold", gate::first()),
        ("cached", gate::second()),
        ("second image", gate::second_with_two_images()),
    ]
    .map(|(case, variant)| {
        let (text, stats) = run(&session, gate::request(variant));
        eprintln!(
            "{name}, gate prompt, {case}: evaluated {}, reused {}, {} images in {} tokens, \
             encoding {:.3?}, first token {:.3?}, total {:.3?}, {} tokens at {:.1} per second\n  \
             {text}",
            stats.evaluated_tokens,
            stats.reused_tokens,
            stats.images,
            stats.image_tokens,
            stats.image_encode_time,
            stats.time_to_first_token.expect("a token"),
            stats.prompt_time + stats.generation_time,
            stats.generated_tokens,
            stats.tokens_per_second()
        );
        if stats.stop_reason != StopReason::MaxTokens {
            let value: Value = serde_json::from_str(&text).expect("JSON");
            validate::matches(&schema, &value).expect("a match with the schema");
        }
        answers.push(text);
        stats
    });
    drop(session);
    // The instruction ends a batch before the image, so both ways round alike.
    let fresh = support::session(&loaded, gate::CONTEXT_TOKENS);
    assert_eq!(run(&fresh, gate::request(gate::second())).0, answers[1]);
    eprintln!(
        "{name}: estimated {} MiB: {estimate:?}",
        estimate.total() >> 20
    );
    (cold, cached)
}

#[test]
fn the_gate_prompt_is_the_same_every_time() {
    let request = gate::request(gate::second_with_two_images());
    assert_eq!(request, gate::request(gate::second_with_two_images()));
    assert_eq!(request.images.len(), 2);
    let instruction = gate::instruction();
    assert!(!instruction.contains(IMAGE_MARKER));
    for tool in gate::schema()["items"]["oneOf"].as_array().expect("tools") {
        let name = tool["properties"]["tool"]["const"]
            .as_str()
            .expect("a name");
        assert!(instruction.contains(&format!("\n{name}\n")), "{name}");
    }
}
