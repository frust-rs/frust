//! Converts a JSON Schema to a GBNF grammar, so a model can only write JSON that matches it.
//!
//! The supported subset:
//!
//! | Schema | Rule |
//! |---|---|
//! | `object` | `properties` is needed; `required` is honoured. Members come in schema order, with no others: `additionalProperties` may be `false` or absent |
//! | `array` | `items` is needed; `minItems` and `maxItems` up to 2000 |
//! | `string` | `maxLength` up to 2000, counted in characters |
//! | `number`, `integer` | at most 16 digits before and 15 after the point |
//! | `boolean`, `null` | |
//! | `enum`, `const` | scalars only |
//! | `oneOf`, `anyOf` | one of the alternatives; `oneOf` does not check that the others fail, so give each a distinct `const` property first |
//! | `$ref` | `#/$defs/<name>`, not recursive |
//!
//! `title`, `description`, `default`, `examples`, `deprecated`, `readOnly`, `writeOnly`, `$schema`,
//! `$id` and `$comment` are ignored. Every other keyword is [`SchemaError::Unsupported`].
//!
//! The output is compact: at most one space after `:` and `,`, no line breaks, and no `\u` escapes
//! in strings. Strings and arrays without an upper bound end only when the model ends them.

use std::collections::HashMap;
use std::fmt::Write as _;

use serde_json::{Map, Value};

/// llama.cpp silently drops an upper bound above this, and refuses a lower one.
const MAX_REPEAT: u64 = 2000;

/// Keywords that do not change what matches.
const ANNOTATIONS: [&str; 11] = [
    "$schema",
    "$id",
    "$comment",
    "$defs",
    "title",
    "description",
    "default",
    "examples",
    "deprecated",
    "readOnly",
    "writeOnly",
];

/// Why a schema cannot be converted. `path` is a JSON pointer to the schema at fault.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum SchemaError {
    /// The keyword, or this use of it, is outside the supported subset.
    #[error("unsupported JSON Schema keyword `{keyword}` at {path}")]
    Unsupported { keyword: String, path: String },
    /// A bound is above what llama.cpp's grammars take.
    #[error("`{keyword}` at {path} is above {limit}")]
    TooLarge {
        keyword: &'static str,
        path: String,
        limit: u64,
    },
    /// The schema contradicts itself or is malformed.
    #[error("invalid JSON Schema at {path}: {reason}")]
    Invalid { path: String, reason: &'static str },
}

/// Converts a schema to a grammar whose start rule is `root`.
pub fn to_gbnf(schema: &Value) -> Result<String, SchemaError> {
    let mut converter = Converter {
        definitions: schema.get("$defs").and_then(Value::as_object),
        rules: Vec::new(),
        names: HashMap::new(),
        resolved: HashMap::new(),
        resolving: Vec::new(),
    };
    let root = converter.convert(schema, "#")?;
    let mut grammar = format!("root ::= {root}\n");
    for (index, body) in converter.rules.iter().enumerate() {
        let _ = writeln!(grammar, "r{index} ::= {body}");
    }
    Ok(grammar)
}

struct Converter<'a> {
    definitions: Option<&'a Map<String, Value>>,
    /// Rule bodies; rule `n` is called `rn`.
    rules: Vec<String>,
    /// Rule names by body, so equal parts share a rule.
    names: HashMap<String, String>,
    /// Finished definitions and the symbol each became.
    resolved: HashMap<&'a str, String>,
    /// Definitions being converted, to detect recursion.
    resolving: Vec<&'a str>,
}

impl<'a> Converter<'a> {
    /// Converts a schema to one grammar symbol: a rule name or a literal.
    fn convert(&mut self, schema: &'a Value, path: &str) -> Result<String, SchemaError> {
        let Some(schema) = schema.as_object() else {
            return Err(invalid(path, "a schema must be an object"));
        };
        if let Some(target) = schema.get("$ref") {
            only(schema, &["$ref"], path)?;
            return self.reference(target, path);
        }
        if let Some(value) = schema.get("const") {
            only(schema, &["const", "type"], path)?;
            return literal(value, schema.get("type"), "const", path);
        }
        if let Some(values) = schema.get("enum") {
            only(schema, &["enum", "type"], path)?;
            let Some(values) = values.as_array().filter(|values| !values.is_empty()) else {
                return Err(invalid(path, "`enum` must be a list with entries"));
            };
            let literals = values
                .iter()
                .map(|value| literal(value, schema.get("type"), "enum", path))
                .collect::<Result<Vec<_>, _>>()?;
            return Ok(self.rule(literals.join(" | ")));
        }
        for keyword in ["oneOf", "anyOf"] {
            if let Some(schemas) = schema.get(keyword) {
                only(schema, &[keyword], path)?;
                let Some(schemas) = schemas.as_array().filter(|list| !list.is_empty()) else {
                    return Err(invalid(path, "`oneOf` and `anyOf` need alternatives"));
                };
                let symbols = schemas
                    .iter()
                    .enumerate()
                    .map(|(index, schema)| {
                        self.convert(schema, &format!("{path}/{keyword}/{index}"))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                return Ok(self.rule(symbols.join(" | ")));
            }
        }
        match schema.get("type") {
            Some(Value::String(kind)) => match kind.as_str() {
                "object" => self.object(schema, path),
                "array" => self.array(schema, path),
                "string" => self.string(schema, path),
                "number" => {
                    only(schema, &["type"], path)?;
                    Ok(self.rule(
                        r#""-"? ("0" | [1-9] [0-9]{0,15}) ("." [0-9]{1,15})? ([eE] [-+]? [0-9]{1,2})?"#
                            .to_owned(),
                    ))
                }
                "integer" => {
                    only(schema, &["type"], path)?;
                    Ok(self.rule(r#""0" | "-"? [1-9] [0-9]{0,15}"#.to_owned()))
                }
                "boolean" => {
                    only(schema, &["type"], path)?;
                    Ok(self.rule(r#""true" | "false""#.to_owned()))
                }
                "null" => {
                    only(schema, &["type"], path)?;
                    Ok(r#""null""#.to_owned())
                }
                _ => Err(invalid(path, "`type` names no JSON type")),
            },
            Some(_) => Err(unsupported("type", path)),
            None => {
                only(schema, &[], path)?;
                Err(invalid(path, "the schema does not say what it describes"))
            }
        }
    }

    fn reference(&mut self, target: &'a Value, path: &str) -> Result<String, SchemaError> {
        let Some(name) = target
            .as_str()
            .and_then(|text| text.strip_prefix("#/$defs/"))
        else {
            return Err(unsupported("$ref", path));
        };
        let unescaped = name.replace("~1", "/").replace("~0", "~");
        let Some((name, schema)) = self
            .definitions
            .and_then(|definitions| definitions.get_key_value(&unescaped))
        else {
            return Err(invalid(path, "`$ref` names no definition"));
        };
        if let Some(symbol) = self.resolved.get(name.as_str()) {
            return Ok(symbol.clone());
        }
        if self.resolving.contains(&name.as_str()) {
            return Err(unsupported("$ref", path));
        }
        self.resolving.push(name);
        let symbol = self.convert(schema, &format!("#/$defs/{}", escape_pointer(name)))?;
        self.resolving.pop();
        self.resolved.insert(name, symbol.clone());
        Ok(symbol)
    }

    fn object(
        &mut self,
        schema: &'a Map<String, Value>,
        path: &str,
    ) -> Result<String, SchemaError> {
        only(
            schema,
            &["type", "properties", "required", "additionalProperties"],
            path,
        )?;
        if !matches!(
            schema.get("additionalProperties"),
            None | Some(Value::Bool(false))
        ) {
            return Err(unsupported("additionalProperties", path));
        }
        let Some(properties) = schema.get("properties").and_then(Value::as_object) else {
            return Err(invalid(path, "an object needs `properties`"));
        };
        let required = match schema.get("required") {
            None => Vec::new(),
            Some(names) => names
                .as_array()
                .and_then(|names| names.iter().map(Value::as_str).collect::<Option<Vec<_>>>())
                .ok_or_else(|| invalid(path, "`required` must be a list of names"))?,
        };
        if required.iter().any(|name| !properties.contains_key(*name)) {
            return Err(invalid(path, "`required` names an unknown property"));
        }
        let space = self.space();
        let mut members = Vec::with_capacity(properties.len());
        for (name, schema) in properties {
            let property_path = format!("{path}/properties/{}", escape_pointer(name));
            let value = self.convert(schema, &property_path)?;
            let key = quote(&format!("{}:", Value::from(name.as_str())));
            members.push((
                format!("{key} {space} {value}"),
                required.contains(&name.as_str()),
            ));
        }

        // `rest[n]` matches the members from `n` on, after at least one other member.
        let leading = members.iter().take_while(|(_, required)| !required).count();
        let mut rest = String::new();
        let mut alternatives = Vec::new();
        for (index, (member, required)) in members.iter().enumerate().rev() {
            // A member can be the first one when every member before it is optional.
            if index <= leading {
                if index < leading && !rest.is_empty() {
                    rest = self.rule(rest);
                }
                alternatives.push(format!("{member} {rest}").trim_end().to_owned());
            }
            let next = if *required {
                format!("\",\" {space} {member}")
            } else {
                format!("(\",\" {space} {member})?")
            };
            rest = format!("{next} {rest}").trim_end().to_owned();
        }
        alternatives.reverse();
        let body = match alternatives.as_slice() {
            [] => "\"{}\"".to_owned(),
            [only] if leading == 0 => format!("\"{{\" {only} \"}}\""),
            // Without a required member the object may be empty.
            _ if leading == members.len() => {
                format!("\"{{\" ({})? \"}}\"", alternatives.join(" | "))
            }
            _ => format!("\"{{\" ({}) \"}}\"", alternatives.join(" | ")),
        };
        Ok(self.rule(body))
    }

    fn array(&mut self, schema: &'a Map<String, Value>, path: &str) -> Result<String, SchemaError> {
        only(schema, &["type", "items", "minItems", "maxItems"], path)?;
        let Some(items) = schema.get("items") else {
            return Err(invalid(path, "an array needs `items`"));
        };
        let min = bound(schema, "minItems", path)?.unwrap_or(0);
        let max = bound(schema, "maxItems", path)?;
        if max.is_some_and(|max| max < min) {
            return Err(invalid(path, "`maxItems` is below `minItems`"));
        }
        let item = self.convert(items, &format!("{path}/items"))?;
        if max == Some(0) {
            return Ok(r#""[]""#.to_owned());
        }
        let space = self.space();
        let next = self.rule(format!("\",\" {space} {item}"));
        let more = match (min.saturating_sub(1), max) {
            (0, None) => format!("{next}*"),
            (least, None) => format!("{next}{{{least},}}"),
            (least, Some(max)) => format!("{next}{{{least},{}}}", max - 1),
        };
        Ok(self.rule(if min == 0 {
            format!("\"[\" ({item} {more})? \"]\"")
        } else {
            format!("\"[\" {item} {more} \"]\"")
        }))
    }

    fn string(
        &mut self,
        schema: &'a Map<String, Value>,
        path: &str,
    ) -> Result<String, SchemaError> {
        only(schema, &["type", "maxLength"], path)?;
        let max = bound(schema, "maxLength", path)?;
        let character = self.rule(r#"[^"\\\x00-\x1F\x7F] | "\\" ["\\/bfnrt]"#.to_owned());
        Ok(self.rule(match max {
            Some(max) => format!("\"\\\"\" {character}{{0,{max}}} \"\\\"\""),
            None => format!("\"\\\"\" {character}* \"\\\"\""),
        }))
    }

    /// The rule for the optional space after `:` and `,`.
    fn space(&mut self) -> String {
        self.rule(r#"" "?"#.to_owned())
    }

    /// Adds a rule, or finds the one with the same body, and returns its name.
    fn rule(&mut self, body: String) -> String {
        if let Some(name) = self.names.get(&body) {
            return name.clone();
        }
        let name = format!("r{}", self.rules.len());
        self.rules.push(body.clone());
        self.names.insert(body, name.clone());
        name
    }
}

/// Fails on the first keyword that is neither allowed nor an annotation.
fn only(schema: &Map<String, Value>, allowed: &[&str], path: &str) -> Result<(), SchemaError> {
    schema
        .keys()
        .map(String::as_str)
        .find(|key| !allowed.contains(key) && !ANNOTATIONS.contains(key))
        .map_or(Ok(()), |key| Err(unsupported(key, path)))
}

/// A count keyword, limited to [`MAX_REPEAT`].
fn bound(
    schema: &Map<String, Value>,
    keyword: &'static str,
    path: &str,
) -> Result<Option<u64>, SchemaError> {
    let Some(value) = schema.get(keyword) else {
        return Ok(None);
    };
    match value.as_u64() {
        Some(count) if count <= MAX_REPEAT => Ok(Some(count)),
        Some(_) => Err(SchemaError::TooLarge {
            keyword,
            path: path.to_owned(),
            limit: MAX_REPEAT,
        }),
        None => Err(invalid(path, "a bound must be a whole number of 0 or more")),
    }
}

/// The grammar literal of an `enum` or `const` value.
fn literal(
    value: &Value,
    kind: Option<&Value>,
    keyword: &str,
    path: &str,
) -> Result<String, SchemaError> {
    let matches = |kind: &str| match value {
        Value::Null => kind == "null",
        Value::Bool(_) => kind == "boolean",
        Value::String(_) => kind == "string",
        Value::Number(number) => {
            kind == "number" || (kind == "integer" && (number.is_i64() || number.is_u64()))
        }
        Value::Array(_) | Value::Object(_) => false,
    };
    if value.is_array() || value.is_object() {
        return Err(unsupported(keyword, path));
    }
    match kind {
        None => {}
        Some(Value::String(kind)) if matches(kind) => {}
        Some(Value::String(_)) => {
            return Err(invalid(path, "a listed value does not match `type`"));
        }
        Some(_) => return Err(unsupported("type", path)),
    }
    Ok(quote(&value.to_string()))
}

/// A GBNF string literal. `text` is JSON, so it holds no control characters.
fn quote(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

fn escape_pointer(name: &str) -> String {
    name.replace('~', "~0").replace('/', "~1")
}

fn unsupported(keyword: &str, path: &str) -> SchemaError {
    SchemaError::Unsupported {
        keyword: keyword.to_owned(),
        path: path.to_owned(),
    }
}

fn invalid(path: &str, reason: &'static str) -> SchemaError {
    SchemaError::Invalid {
        path: path.to_owned(),
        reason,
    }
}

#[cfg(test)]
mod tests;
