// SPDX-License-Identifier: GPL-2.0-or-later
//! Checks what an assistant sends against the description of the tool.
//!
//! The descriptions are JSON Schema, which every program with this protocol reads. The
//! same text decides here, so the two cannot differ. Only the words that `tools` uses are
//! known. The sentences are for the assistant, which can do it better the next time.
use serde_json::Value;

/// Why these arguments do not fit, or nothing.
pub fn check(schema: &Value, arguments: &Value) -> Result<(), String> {
    let Some(arguments) = arguments.as_object() else {
        return Err("The arguments have to be an object.".into());
    };
    let known = &schema["properties"];
    let names = |names: &mut dyn Iterator<Item = &str>| {
        let names: Vec<_> = names.map(|name| format!("`{name}`")).collect();
        names.join(", ")
    };
    for name in arguments.keys() {
        if known.get(name).is_none() {
            let known = known.as_object().into_iter().flatten();
            let known = names(&mut known.map(|(name, _)| name.as_str()));
            let known = if known.is_empty() {
                "nothing".into()
            } else {
                known
            };
            return Err(format!("There is no `{name}`. This tool takes {known}."));
        }
    }
    let needed = schema["required"].as_array().into_iter().flatten();
    let mut missing = needed
        .filter_map(Value::as_str)
        .filter(|name| !arguments.contains_key(*name));
    let missing = names(&mut missing);
    if !missing.is_empty() {
        return Err(format!("This is missing: {missing}."));
    }
    for (name, value) in arguments {
        let schema = &known[name];
        if !fits(schema, value) {
            return Err(format!("`{name}` has to be {}.", describe(schema)));
        }
    }
    Ok(())
}

/// The kinds of values that the schema allows.
fn kinds(schema: &Value) -> Vec<&str> {
    match &schema["type"] {
        Value::Array(kinds) => kinds.iter().filter_map(Value::as_str).collect(),
        kind => kind.as_str().into_iter().collect(),
    }
}

fn fits(schema: &Value, value: &Value) -> bool {
    let limit = |name: &str| schema[name].as_i64();
    let is_inside = |number: i64, lowest: &str, highest: &str| {
        limit(lowest).is_none_or(|lowest| number >= lowest)
            && limit(highest).is_none_or(|highest| number <= highest)
    };
    let is_choice = schema["enum"]
        .as_array()
        .is_none_or(|all| all.contains(value));
    let fits_kind = |kind: &str| match (kind, value) {
        ("string", Value::String(text)) => {
            is_inside(text.chars().count() as i64, "minLength", "maxLength")
        }
        ("boolean", Value::Bool(_)) => true,
        ("integer", Value::Number(number)) => {
            let number = number.as_i64();
            number.is_some_and(|number| is_inside(number, "minimum", "maximum"))
        }
        ("array", Value::Array(values)) => {
            is_inside(values.len() as i64, "minItems", "maxItems")
                && values.iter().all(|value| fits(&schema["items"], value))
        }
        _ => false,
    };
    is_choice && kinds(schema).into_iter().any(fits_kind)
}

/// What fits, in words.
fn describe(schema: &Value) -> String {
    if let Some(choices) = schema["enum"].as_array() {
        let choices: Vec<_> = choices.iter().map(Value::to_string).collect();
        return format!("one of {}", choices.join(", "));
    }
    let range = |lowest: &str, highest: &str| {
        let (lowest, highest) = (schema[lowest].as_i64(), schema[highest].as_i64());
        Some(match (lowest, highest) {
            (None, None) => return None,
            (Some(lowest), None) => format!("{lowest} or more"),
            (None, Some(highest)) => format!("at most {highest}"),
            (Some(lowest), Some(highest)) => format!("{lowest} to {highest}"),
        })
    };
    let describe_kind = |kind| match kind {
        "string" => range("minLength", "maxLength").map_or("a text".into(), |range| {
            format!("a text of {range} letters")
        }),
        "boolean" => "true or false".into(),
        "integer" => range("minimum", "maximum").map_or("a whole number".into(), |range| {
            format!("a whole number, {range}")
        }),
        _ => {
            let count = range("minItems", "maxItems").unwrap_or("any length".into());
            format!("a list of {count}, each {}", describe(&schema["items"]))
        }
    };
    let kinds: Vec<String> = kinds(schema).into_iter().map(describe_kind).collect();
    kinds.join(" or ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn arguments_have_to_fit_the_description() {
        let schema = json!({"type": "object", "properties": {
            "level": {"type": "integer", "minimum": 0, "maximum": 100},
            "value": {"type": ["string", "integer"], "maxLength": 3},
            "keys": {"type": "array", "minItems": 1, "maxItems": 2,
                "items": {"type": "string", "enum": ["up", "ok"]}},
            "on": {"type": "boolean"},
        }, "required": ["level", "on"], "additionalProperties": false});
        let good = json!({"level": 0, "on": true, "value": "abc", "keys": ["ok", "up"]});
        assert_eq!(check(&schema, &good), Ok(()));
        assert_eq!(check(&json!({"type": "object"}), &json!({})), Ok(()));
        let with = |name: &str, value: Value| {
            let mut arguments = good.clone();
            arguments[name] = value;
            check(&schema, &arguments).unwrap_err()
        };
        let level = "`level` has to be a whole number, 0 to 100.";
        for value in [json!(-1), json!(101), json!("5"), json!(1.5), json!(null)] {
            assert_eq!(with("level", value), level);
        }
        assert_eq!(with("on", json!("true")), "`on` has to be true or false.");
        let keys = "`keys` has to be a list of 1 to 2, each one of \"up\", \"ok\".";
        for value in [
            json!([]),
            json!(["ok", "ok", "ok"]),
            json!(["down"]),
            json!("ok"),
        ] {
            assert_eq!(with("keys", value), keys);
        }
        assert_eq!(
            with("value", json!("long")),
            "`value` has to be a text of at most 3 letters or a whole number."
        );
        let text = with("colour", json!(1));
        assert_eq!(
            text,
            "There is no `colour`. This tool takes `keys`, `level`, `on`, `value`."
        );
        assert_eq!(
            check(&schema, &json!({"value": 5})).unwrap_err(),
            "This is missing: `level`, `on`."
        );
        let text = check(&json!({"type": "object"}), &json!({"a": 1})).unwrap_err();
        assert_eq!(text, "There is no `a`. This tool takes nothing.");
        assert!(check(&schema, &json!([])).is_err());
    }
}
