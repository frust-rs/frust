use serde_json::{Value, json};

use super::*;
use crate::ffi::tests::grammar_accepts;

/// Converts the schema and checks texts that must match and texts that must not.
fn check(schema: Value, valid: &[&str], rejected: &[&str]) {
    let gbnf = to_gbnf(&schema).expect("convert");
    for text in valid {
        serde_json::from_str::<Value>(text).expect("the sample is JSON");
        assert!(grammar_accepts(&gbnf, text), "must accept {text}\n{gbnf}");
    }
    for text in rejected {
        assert!(!grammar_accepts(&gbnf, text), "must reject {text}\n{gbnf}");
    }
}

fn unsupported_at(schema: Value) -> (String, String) {
    match to_gbnf(&schema) {
        Err(SchemaError::Unsupported { keyword, path }) => (keyword, path),
        other => panic!("expected an unsupported keyword, got {other:?}"),
    }
}

fn is_invalid(schema: Value) -> bool {
    matches!(to_gbnf(&schema), Err(SchemaError::Invalid { .. }))
}

#[test]
fn scalars() {
    check(
        json!({"type": "boolean"}),
        &["true", "false"],
        &["null", "True", ""],
    );
    check(json!({"type": "null"}), &["null"], &["0"]);
    check(
        json!({"type": "integer"}),
        &["0", "-7", "1234567890123456"],
        &["-0", "01", "1.0", "12345678901234567", "-"],
    );
    check(
        json!({"type": "number"}),
        &["0", "-0.5", "12.25", "1e9", "2.5E-3"],
        &[".5", "1.", "00", "+1", "1e", "NaN"],
    );
}

#[test]
fn strings() {
    check(
        json!({"type": "string"}),
        &[r#""""#, r#""a \"b\" \\ \n""#, "\"\u{e9} \u{1f980}\""],
        &["\"a\nb\"", "\"open", r#""\x""#, r#""a"b"#],
    );
    check(
        json!({"type": "string", "maxLength": 3}),
        &[
            r#""""#,
            r#""abc""#,
            "\"\u{e9}\u{e9}\u{1f980}\"",
            r#""\n\n\n""#,
        ],
        &[r#""abcd""#],
    );
    check(
        json!({"type": "string", "maxLength": 0}),
        &[r#""""#],
        &[r#""a""#],
    );
}

#[test]
fn enum_and_const() {
    check(
        json!({"enum": ["a\"b", "c\\d", 1, -2.5, true, null]}),
        &[r#""a\"b""#, r#""c\\d""#, "1", "-2.5", "true", "null"],
        &["2", "a", "false"],
    );
    check(
        json!({"type": "string", "const": "x"}),
        &[r#""x""#],
        &[r#""y""#],
    );
}

#[test]
fn objects_keep_schema_order_and_allow_no_extras() {
    check(
        json!({
            "type": "object",
            "properties": {"z": {"type": "integer"}, "a": {"type": "null"}},
            "required": ["a", "z"],
            "additionalProperties": false
        }),
        &[r#"{"z":1,"a":null}"#, r#"{"z": 1, "a": null}"#],
        &[
            r#"{"a":null,"z":1}"#,
            r#"{"z":1}"#,
            r#"{"z":1,"a":null,"b":1}"#,
            r#"{"z":  1,"a":null}"#,
            "{}",
        ],
    );
    check(
        json!({"type": "object", "properties": {}}),
        &["{}"],
        &[r#"{"a":1}"#],
    );
}

#[test]
fn optional_properties_may_be_left_out_in_any_combination() {
    let schema = |required: Value| {
        json!({
            "type": "object",
            "properties": {
                "a": {"type": "integer"}, "b": {"type": "integer"},
                "c": {"type": "integer"}, "d": {"type": "integer"}
            },
            "required": required,
            "additionalProperties": false
        })
    };
    let names = ["a", "b", "c", "d"];
    for required in 0..16u32 {
        let listed: Vec<_> = (0..4)
            .filter(|bit| required >> bit & 1 == 1)
            .map(|bit| names[bit])
            .collect();
        let gbnf = to_gbnf(&schema(json!(listed))).expect("convert");
        for present in 0..16u32 {
            let members: Vec<_> = (0..4)
                .filter(|bit| present >> bit & 1 == 1)
                .map(|bit| format!("\"{}\":{bit}", names[bit]))
                .collect();
            let text = format!("{{{}}}", members.join(","));
            assert_eq!(
                grammar_accepts(&gbnf, &text),
                present & required == required,
                "required {listed:?}, text {text}\n{gbnf}"
            );
        }
        assert!(!grammar_accepts(&gbnf, r#"{"b":1,"a":1,"c":1,"d":1}"#));
        assert!(!grammar_accepts(
            &gbnf,
            r#"{"a":1,"b":1,"c":1,"d":1,"e":1}"#
        ));
        assert!(!grammar_accepts(&gbnf, r#"{,"a":1,"b":1,"c":1,"d":1}"#));
    }
}

#[test]
fn arrays_respect_both_bounds() {
    let array = |min: Option<u32>, max: Option<u32>| {
        let mut schema = json!({"type": "array", "items": {"type": "integer"}});
        if let Some(min) = min {
            schema["minItems"] = json!(min);
        }
        if let Some(max) = max {
            schema["maxItems"] = json!(max);
        }
        to_gbnf(&schema).expect("convert")
    };
    for min in [None, Some(0), Some(1), Some(3)] {
        for max in [None, Some(0), Some(1), Some(3), Some(5)] {
            if max.is_some_and(|max| max < min.unwrap_or(0)) {
                continue;
            }
            let gbnf = array(min, max);
            for count in 0..7u32 {
                let text = format!("[{}]", vec!["1"; count as usize].join(","));
                let fits = count >= min.unwrap_or(0) && max.is_none_or(|max| count <= max);
                assert_eq!(
                    grammar_accepts(&gbnf, &text),
                    fits,
                    "{min:?} {max:?} {text}\n{gbnf}"
                );
            }
        }
    }
}

#[test]
fn a_bounded_array_of_number_pairs() {
    check(
        json!({
            "type": "array", "minItems": 2, "maxItems": 8,
            "items": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2}
        }),
        &[
            "[[0,0],[1.5,-2]]",
            "[[1,2], [3, 4],[5,6],[7,8],[1,2],[3,4],[5,6],[7,8]]",
        ],
        &[
            "[[0,0]]",
            "[[0,0],[1]]",
            "[[0,0],[1,2,3]]",
            "[[1,2],[3,4],[5,6],[7,8],[1,2],[3,4],[5,6],[7,8],[9,9]]",
        ],
    );
}

#[test]
fn a_const_discriminator_selects_one_of_many_alternatives() {
    // Every alternative takes a field of its own name, so a mixed-up pair must fail.
    let alternatives: Vec<_> = (0..19)
        .map(|index| {
            json!({
                "type": "object",
                "properties": {
                    "kind": if index % 2 == 0 { json!({"const": format!("k{index}")}) } else { json!({"enum": [format!("k{index}")]}) },
                    format!("f{index}"): {"type": "integer"}
                },
                "required": ["kind", format!("f{index}")],
                "additionalProperties": false
            })
        })
        .collect();
    let gbnf = to_gbnf(&json!({"oneOf": alternatives})).expect("convert");
    for index in 0..19 {
        let other = (index + 1) % 19;
        assert!(grammar_accepts(
            &gbnf,
            &format!(r#"{{"kind":"k{index}","f{index}":1}}"#)
        ));
        assert!(!grammar_accepts(
            &gbnf,
            &format!(r#"{{"kind":"k{index}","f{other}":1}}"#)
        ));
    }
    assert!(!grammar_accepts(&gbnf, r#"{"kind":"k19","f19":1}"#));
}

#[test]
fn any_of_and_references() {
    check(
        json!({
            "$defs": {"id": {"type": "integer"}, "a/b": {"$ref": "#/$defs/id"}},
            "anyOf": [{"$ref": "#/$defs/a~1b"}, {"type": "null"}, {"type": "array", "items": {"$ref": "#/$defs/id"}}]
        }),
        &["5", "null", "[1,2]"],
        &["true", "[null]"],
    );
}

#[test]
fn annotations_are_ignored() {
    check(
        json!({"$schema": "x", "title": "t", "description": "d", "default": 1, "type": "integer"}),
        &["1"],
        &["null"],
    );
}

#[test]
fn unsupported_keywords_are_named_with_their_path() {
    for (keyword, value) in [
        ("minimum", json!(1)),
        ("maximum", json!(1)),
        ("exclusiveMinimum", json!(1)),
        ("multipleOf", json!(2)),
    ] {
        let mut schema = json!({"type": "object", "properties": {"a/b": {"type": "number"}}});
        schema["properties"]["a/b"][keyword] = value;
        assert_eq!(
            unsupported_at(schema),
            (keyword.to_owned(), "#/properties/a~1b".to_owned())
        );
    }
    for (keyword, value) in [
        ("pattern", json!("a")),
        ("format", json!("date")),
        ("minLength", json!(1)),
    ] {
        let mut schema = json!({"type": "array", "items": {"type": "string"}});
        schema["items"][keyword] = value;
        assert_eq!(
            unsupported_at(schema),
            (keyword.to_owned(), "#/items".to_owned())
        );
    }
    for keyword in ["allOf", "not", "if", "then", "patternProperties"] {
        let mut schema = json!({});
        schema[keyword] = json!({});
        assert_eq!(unsupported_at(schema).0, keyword);
    }
    assert_eq!(
        unsupported_at(json!({"type": ["string", "null"]})).0,
        "type"
    );
    assert_eq!(unsupported_at(json!({"enum": [[1]]})).0, "enum");
    assert_eq!(unsupported_at(json!({"const": {}})).0, "const");
    assert_eq!(
        unsupported_at(json!({"type": "object", "properties": {}, "additionalProperties": true})).0,
        "additionalProperties"
    );
    assert_eq!(
        unsupported_at(json!({"type": "object", "oneOf": [{"type": "null"}]})).0,
        "type"
    );
    assert_eq!(unsupported_at(json!({"$ref": "other.json"})).0, "$ref");
}

#[test]
fn a_recursive_reference_is_unsupported() {
    let schema = json!({
        "$defs": {"tree": {"type": "array", "items": {"$ref": "#/$defs/tree"}}},
        "$ref": "#/$defs/tree"
    });
    assert_eq!(
        unsupported_at(schema),
        ("$ref".to_owned(), "#/$defs/tree/items".to_owned())
    );
}

#[test]
fn malformed_schemas_are_invalid() {
    assert!(is_invalid(json!(true)));
    assert!(is_invalid(json!({})));
    assert!(is_invalid(json!({"type": "text"})));
    assert!(is_invalid(json!({"type": "object"})));
    assert!(is_invalid(
        json!({"type": "object", "properties": {}, "required": ["a"]})
    ));
    assert!(is_invalid(json!({"type": "array"})));
    assert!(is_invalid(
        json!({"type": "array", "items": {"type": "null"}, "minItems": 2, "maxItems": 1})
    ));
    assert!(is_invalid(json!({"type": "string", "maxLength": -1})));
    assert!(is_invalid(json!({"type": "string", "enum": [1]})));
    assert!(is_invalid(json!({"enum": []})));
    assert!(is_invalid(json!({"oneOf": []})));
    assert!(is_invalid(json!({"$ref": "#/$defs/none"})));
}

#[test]
fn the_largest_bound_works_and_a_larger_one_is_refused() {
    let gbnf = to_gbnf(&json!({"type": "string", "maxLength": 2000})).expect("convert");
    assert!(grammar_accepts(
        &gbnf,
        &format!("\"{}\"", "ab ".repeat(600))
    ));
    assert!(!grammar_accepts(
        &gbnf,
        &format!("\"{}\"", "ab ".repeat(700))
    ));
    assert_eq!(
        to_gbnf(&json!({"type": "string", "maxLength": 2001})),
        Err(SchemaError::TooLarge {
            keyword: "maxLength",
            path: "#".to_owned(),
            limit: 2000
        })
    );
}

/// A small deterministic number source for the generated samples.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }

    /// A random value that matches the schema. Every object has its members in schema order.
    fn sample(&mut self, root: &Value, schema: &Value) -> Value {
        if let Some(target) = schema["$ref"].as_str() {
            return self.sample(root, root.pointer(&target[1..]).expect("definition"));
        }
        if let Some(value) = schema.get("const") {
            return value.clone();
        }
        if let Some(values) = schema["enum"].as_array() {
            return values[self.below(values.len() as u64) as usize].clone();
        }
        if let Some(schemas) = schema["oneOf"].as_array() {
            let index = self.below(schemas.len() as u64) as usize;
            return self.sample(root, &schemas[index]);
        }
        match schema["type"].as_str().expect("a type") {
            "object" => {
                let required = schema["required"].as_array().expect("required");
                let members = schema["properties"].as_object().expect("properties");
                let chosen = members
                    .iter()
                    .filter(|(name, _)| required.contains(&json!(name)) || self.below(2) == 0)
                    .collect::<Vec<_>>();
                chosen
                    .into_iter()
                    .map(|(name, schema)| (name.clone(), self.sample(root, schema)))
                    .collect::<serde_json::Map<_, _>>()
                    .into()
            }
            "array" => {
                let min = schema["minItems"].as_u64().unwrap_or(0);
                let max = schema["maxItems"].as_u64().unwrap_or(5);
                let count = min + self.below(max - min + 1);
                (0..count)
                    .map(|_| self.sample(root, &schema["items"]))
                    .collect()
            }
            "string" => {
                let alphabet = ['a', ' ', '"', '\\', '\n', '\u{e9}', '\u{1f980}', '}'];
                let length = self.below(schema["maxLength"].as_u64().unwrap_or(9) + 1);
                (0..length)
                    .map(|_| alphabet[self.below(8) as usize])
                    .collect::<String>()
                    .into()
            }
            "integer" => json!(self.below(2000) as i64 - 1000),
            "number" => json!((self.below(200_000) as f64 - 100_000.0) / 64.0),
            "boolean" => json!(self.below(2) == 0),
            other => panic!("no sample for {other}"),
        }
    }
}

fn check_samples(schema: &Value, grammars: &[&str]) {
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    for _ in 0..150 {
        let text = random.sample(schema, schema).to_string();
        for gbnf in grammars {
            assert!(grammar_accepts(gbnf, &text), "{text}\n{gbnf}");
            // Cut short, or with a stray character, it is no longer a match.
            assert!(!grammar_accepts(gbnf, &text[..text.len() - 1]), "{text}");
            assert!(!grammar_accepts(gbnf, &format!("{text}]")), "{text}");
        }
    }
}

#[test]
fn a_name_and_arguments_schema_accepts_generated_and_written_samples() {
    let schema = json!({
        "type": "array",
        "items": {
            "type": "object",
            "properties": {
                "name": {"enum": ["search", "open"]},
                "arguments": {
                    "type": "object",
                    "properties": {"query": {"type": "string"}, "limit": {"type": "integer"}},
                    "required": ["query"],
                    "additionalProperties": false
                }
            },
            "required": ["name", "arguments"],
            "additionalProperties": false
        }
    });
    check(
        schema.clone(),
        &[
            "[]",
            r#"[{"name":"search","arguments":{"query":"rust \"ui\"","limit":5}}]"#,
            r#"[{"name": "open", "arguments": {"query": "a"}}, {"name": "open", "arguments": {"query": ""}}]"#,
        ],
        &[
            r#"[{"name":"delete","arguments":{"query":"a"}}]"#,
            r#"[{"name":"open"}]"#,
            r#"[{"name":"open","arguments":{"limit":5}}]"#,
        ],
    );
    check_samples(&schema, &[&to_gbnf(&schema).expect("convert")]);
}

#[test]
fn the_tool_call_schema_and_its_handwritten_grammar_accept_the_same_samples() {
    let schema: Value =
        serde_json::from_str(include_str!("../../tests/fixtures/tool_calls.schema.json"))
            .expect("the fixture is JSON");
    assert!(
        schema["items"]["oneOf"]
            .as_array()
            .is_some_and(|tools| tools.len() >= 19)
    );
    let converted = to_gbnf(&schema).expect("convert");
    let written = include_str!("../../tests/fixtures/tool_calls.gbnf");
    check_samples(&schema, &[&converted, written]);
    for text in [
        "[]",
        r#"[{"tool":"circle","x":1,"y":2}]"#,
        r#"[{"tool":"clear","x":1}]"#,
        r#"[{"tool":"fly"}]"#,
        r#"[{"x":1,"y":2,"tool":"move_to"}]"#,
        r#"[{"tool":"polyline","points":[[1,2]]}]"#,
        r#"[{"tool":"circle","x":1,"y":2,"radius":3,"color":"red","width":1}]"#,
    ] {
        assert!(!grammar_accepts(&converted, text), "{text}");
        assert!(!grammar_accepts(written, text), "{text}");
    }
}
