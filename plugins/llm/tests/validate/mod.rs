//! A JSON Schema validator for the converter's subset, written independently of it.

use serde_json::{Value, json};

/// Checks a value against a schema and its `$defs`.
pub fn matches(schema: &Value, value: &Value) -> Result<(), String> {
    check(schema, schema, value)
}

fn check(root: &Value, schema: &Value, value: &Value) -> Result<(), String> {
    let fail = |why: &str| Err(format!("{value} {why}"));
    let count = |key: &str| schema[key].as_u64().map(|count| count as usize);
    if let Some(target) = schema["$ref"].as_str() {
        let target = root.pointer(&target[1..]).ok_or("a dangling reference")?;
        return check(root, target, value);
    }
    if schema
        .get("const")
        .is_some_and(|expected| expected != value)
    {
        return fail("is not the constant");
    }
    if schema["enum"]
        .as_array()
        .is_some_and(|values| !values.contains(value))
    {
        return fail("is not listed");
    }
    if let Some(schemas) = schema["oneOf"].as_array() {
        let hits = schemas
            .iter()
            .filter(|schema| check(root, schema, value).is_ok())
            .count();
        if hits != 1 {
            return fail(&format!("matches {hits} alternatives"));
        }
    }
    match schema["type"].as_str() {
        None => Ok(()),
        Some("object") => {
            let Some(members) = value.as_object() else {
                return fail("is no object");
            };
            for name in schema["required"].as_array().into_iter().flatten() {
                if !members.contains_key(name.as_str().unwrap_or_default()) {
                    return fail(&format!("lacks {name}"));
                }
            }
            for (name, member) in members {
                let Some(schema) = schema["properties"].get(name) else {
                    return fail(&format!("has the extra member {name}"));
                };
                check(root, schema, member)?;
            }
            Ok(())
        }
        Some("array") => {
            let Some(items) = value.as_array() else {
                return fail("is no array");
            };
            if count("minItems").is_some_and(|min| items.len() < min)
                || count("maxItems").is_some_and(|max| items.len() > max)
            {
                return fail("has a wrong length");
            }
            items
                .iter()
                .try_for_each(|item| check(root, &schema["items"], item))
        }
        Some("string") => match value.as_str() {
            None => fail("is no string"),
            Some(text) if count("maxLength").is_some_and(|max| text.chars().count() > max) => {
                fail("is too long")
            }
            Some(_) => Ok(()),
        },
        Some("integer") if value.is_i64() || value.is_u64() => Ok(()),
        Some("number") if value.is_number() => Ok(()),
        Some("boolean") if value.is_boolean() => Ok(()),
        Some("null") if value.is_null() => Ok(()),
        Some(kind) => fail(&format!("is no {kind}")),
    }
}

#[test]
fn the_validator_rejects_what_the_schema_does() {
    let schema: Value = serde_json::from_str(include_str!("../fixtures/tool_calls.schema.json"))
        .expect("the fixture is JSON");
    let valid = json!([
        {"tool": "circle", "x": 1, "y": 2.5, "radius": 3, "color": "red"},
        {"tool": "polyline", "points": [[0, 0], [1, 1]]}
    ]);
    assert_eq!(matches(&schema, &valid), Ok(()));
    for invalid in [
        json!([]),
        json!({}),
        json!([{"tool": "circle", "x": 1, "y": 2}]),
        json!([{"tool": "clear", "x": 1}]),
        json!([{"tool": "fly"}]),
        json!([{"tool": "undo", "steps": 1.5}]),
        json!([{"tool": "set_color", "color": "pink"}]),
        json!([{"tool": "polyline", "points": [[0, 0], [1]]}]),
        json!([{"tool": "add_layer", "name": "a name of more than twenty characters"}]),
    ] {
        assert!(matches(&schema, &invalid).is_err(), "{invalid}");
    }
}
