//! The gate prompt: the fixed request shape that every platform times.
//!
//! In order: a fixed instruction with a tool list of about 3,000 tokens, one image of 512 by 512
//! pixels, a short block of numbers, and a short request. The reply is a tool call constrained by
//! the schema fixture. Only the instruction stays the same between requests.
//!
//! Needs nothing but `frust_llm` and `serde_json`, so another program can include this file and
//! `images.rs` next to it by path.

use std::fmt::Write;

use frust_llm::{
    ChatMessage, Constraint, IMAGE_MARKER, ImageInput, Prompt, Request, Role, Sampling,
};
use serde_json::{Map, Value, json};

use super::images::{BLACK, BLUE, GREEN, RED, Shape, picture, square_and_circle};

const SCHEMA: &str = include_str!("../fixtures/tool_calls.schema.json");

/// Replies are 30 to 100 tokens; a reply that is not complete by then is cut.
pub const MAX_REPLY_TOKENS: usize = 100;

/// The context size the gate runs with.
pub const CONTEXT_TOKENS: u32 = 8192;

/// One photo's worth of changing input.
pub struct Variant {
    pub images: Vec<ImageInput>,
    numbers: &'static str,
    request: &'static str,
}

/// The first request of a run.
pub fn first() -> Variant {
    Variant {
        images: vec![square_and_circle(512)],
        numbers: "width 412, height 305, angle 12.5, margin 24, scale 0.75, layer 2",
        request: "Draw a circle around the red square, then write its name above it.",
    }
}

/// The second request: another image, other numbers and another question.
pub fn second() -> Variant {
    Variant {
        images: vec![blue_circle()],
        numbers: "width 388, height 290, angle 47, margin 16, scale 1.25, layer 5",
        request: "Draw a rectangle around the blue circle, then write its name below it.",
    }
}

/// The second request with one more image behind the first.
pub fn second_with_two_images() -> Variant {
    let mut variant = second();
    variant
        .images
        .push(picture(512, &[(Shape::Square, GREEN, [0.5, 0.5], 0.3)]));
    variant
}

fn blue_circle() -> ImageInput {
    picture(
        512,
        &[
            (Shape::Circle, BLUE, [0.6, 0.42], 0.27),
            (Shape::Square, BLACK, [0.16, 0.8], 0.1),
            (Shape::Square, RED, [0.86, 0.86], 0.06),
        ],
    )
}

/// The complete greedy request.
pub fn request(variant: Variant) -> Request {
    let markers = IMAGE_MARKER.repeat(variant.images.len());
    let user = format!(
        "{markers}\nMeasurements: {}.\nRequest: {}",
        variant.numbers, variant.request
    );
    Request {
        images: variant.images,
        sampling: Sampling::greedy(),
        max_tokens: MAX_REPLY_TOKENS,
        constraint: Constraint::Schema(schema()),
        ..Request::new(Prompt::Chat(vec![
            ChatMessage::new(Role::System, instruction()),
            ChatMessage::new(Role::User, user),
        ]))
    }
}

/// The tool-call fixture with exactly two calls of at most four points, which keeps the reply
/// short.
pub fn schema() -> Value {
    let mut schema: Value = serde_json::from_str(SCHEMA).expect("the fixture is JSON");
    schema["minItems"] = json!(2);
    schema["maxItems"] = json!(2);
    for tool in schema["items"]["oneOf"]
        .as_array_mut()
        .into_iter()
        .flatten()
    {
        if let Some(points) = tool["properties"].get_mut("points") {
            points["maxItems"] = json!(4);
        }
    }
    schema
}

/// The cached part: rules, and every tool of the schema with its parameters and examples.
pub fn instruction() -> String {
    let mut text = String::from(
        "You control a drawing app. You see a photo of a page, a few measurements and a request. \
         Reply only with a JSON array of two tool calls.\n\nRules:\n",
    );
    for (number, rule) in RULES.iter().enumerate() {
        let _ = writeln!(text, "{}. {rule}", number + 1);
    }
    text.push_str("\nTools:\n");
    let schema = schema();
    for tool in schema["items"]["oneOf"].as_array().into_iter().flatten() {
        describe(&schema, tool, &mut text);
    }
    text
}

const RULES: [&str; 12] = [
    "Coordinates start at the top left corner of the page. x grows to the right, y grows down.",
    "All lengths are in millimetres, all angles in degrees, clockwise from the x axis.",
    "Use the measurements as they are given. Never invent a measurement that is missing.",
    "Call the tools in the order in which the pen has to move. Later calls draw over earlier ones.",
    "Leave optional parameters out unless the request or the photo asks for them.",
    "Prefer one call that draws a whole shape over several calls that draw its edges.",
    "Keep every point inside the page. Move a shape rather than letting it cross the margin.",
    "A color stays active until another call changes it. The page starts with black.",
    "Layers are numbered from 1, from the back to the front. New layers go to the front.",
    "Write text in the language of the request, and keep it short enough for one line.",
    "When the photo and the request disagree, follow the request.",
    "Do not explain the calls, and do not repeat the request.",
];

fn describe(schema: &Value, tool: &Value, text: &mut String) {
    let properties = tool["properties"].as_object().expect("properties");
    let name = properties["tool"]["const"].as_str().expect("a tool name");
    let is_required = |key: &str| {
        tool["required"]
            .as_array()
            .is_some_and(|required| required.iter().any(|name| name == key))
    };
    let _ = writeln!(text, "\n{name}");
    for (key, property) in properties.iter().filter(|(key, _)| *key != "tool") {
        let need = if is_required(key) {
            "required"
        } else {
            "optional"
        };
        let _ = writeln!(text, "- {key} ({need}): {}", kind(schema, property));
    }
    for round in 1..=4 {
        let mut call = Map::new();
        for (index, (key, property)) in properties.iter().enumerate() {
            if round % 2 == 0 || is_required(key) {
                call.insert(key.clone(), sample(schema, property, round * 10 + index));
            }
        }
        let _ = writeln!(text, "Example {round}: {}", Value::Object(call));
    }
}

fn resolve<'a>(schema: &'a Value, property: &'a Value) -> &'a Value {
    property["$ref"]
        .as_str()
        .and_then(|target| schema.pointer(&target[1..]))
        .unwrap_or(property)
}

fn kind(schema: &Value, property: &Value) -> String {
    let property = resolve(schema, property);
    if let Some(values) = property["enum"].as_array() {
        let values: Vec<_> = values.iter().filter_map(Value::as_str).collect();
        return format!("one of {}", values.join(", "));
    }
    match property["type"].as_str() {
        Some("array") => format!(
            "{} to {} points, each as [x, y]",
            property["minItems"], property["maxItems"]
        ),
        Some("string") => format!("text of at most {} characters", property["maxLength"]),
        Some("integer") => "a whole number".to_owned(),
        Some("boolean") => "true or false".to_owned(),
        _ => "a number".to_owned(),
    }
}

fn sample(schema: &Value, property: &Value, seed: usize) -> Value {
    let property = resolve(schema, property);
    if let Some(constant) = property.get("const") {
        return constant.clone();
    }
    if let Some(values) = property["enum"].as_array() {
        return values[seed % values.len()].clone();
    }
    match property["type"].as_str() {
        Some("array") => json!([
            [seed, seed + 5],
            [seed + 20, seed + 5],
            [seed + 20, seed + 30]
        ]),
        Some("string") => json!(["first floor", "north side"][seed % 2]),
        Some("integer") => json!(seed % 7 + 1),
        Some("boolean") => json!(seed.is_multiple_of(2)),
        _ => json!(seed * 3),
    }
}
