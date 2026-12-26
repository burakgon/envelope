//! JSON schemas of the tools, written for models: small, without references
//! some clients can't follow, and forgiving when read.

use std::sync::Arc;

use rmcp::model::JsonObject;
use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::fail::{Fail, Result};

fn schema<T: JsonSchema>(settings: SchemaSettings) -> JsonObject {
    let settings = settings.with(|s| {
        s.inline_subschemas = true;
        s.meta_schema = None;
    });
    let schema = settings.into_generator().into_root_schema_for::<T>();
    let mut value = schema.to_value();
    trim(&mut value);
    match value {
        Value::Object(mut object) => {
            object.remove("title");
            object.remove("description");
            object
        }
        _ => JsonObject::new(),
    }
}

/// Leaves out what says nothing to a model: `null` for what may simply be
/// missing, and Rust's names of number types.
fn trim(value: &mut Value) {
    match value {
        Value::Object(object) => {
            if object.get("default").is_some_and(Value::is_null) {
                object.remove("default");
            }
            if object
                .get("format")
                .and_then(Value::as_str)
                .is_some_and(|f| f.contains("int") || f == "float" || f == "double")
            {
                object.remove("format");
            }
            if let Some(Value::Array(types)) = object.get_mut("type") {
                types.retain(|t| t != "null");
                if let [one] = types.as_slice() {
                    let one = one.clone();
                    object.insert("type".into(), one);
                }
            }
            if let Some(Value::Array(values)) = object.get_mut("enum") {
                values.retain(|v| !v.is_null());
            }
            // `anyOf: [thing, null]` is the thing.
            if let Some(Value::Array(any)) = object.get_mut("anyOf") {
                any.retain(|s| s.get("type").is_none_or(|t| t != "null"));
                if any.len() == 1
                    && let Some(Value::Object(only)) = any.pop()
                {
                    object.remove("anyOf");
                    for (key, value) in only {
                        object.entry(key).or_insert(value);
                    }
                }
            }
            object.values_mut().for_each(trim);
        }
        Value::Array(all) => all.iter_mut().for_each(trim),
        _ => {}
    }
}

pub fn input<T: JsonSchema>() -> Arc<JsonObject> {
    let mut object = schema::<T>(SchemaSettings::draft2020_12());
    // A tool without arguments still takes an object.
    object
        .entry("properties")
        .or_insert_with(|| Value::Object(JsonObject::new()));
    Arc::new(object)
}

pub fn output<T: JsonSchema>() -> Arc<JsonObject> {
    Arc::new(schema::<T>(SchemaSettings::draft2020_12().for_serialize()))
}

/// The arguments of a call. Some clients write lists and numbers as text;
/// where the schema wants something else than text, that is what was meant.
pub fn read<T: DeserializeOwned>(arguments: JsonObject, schema: &JsonObject) -> Result<T> {
    let first = match serde_json::from_value(Value::Object(arguments.clone())) {
        Ok(read) => return Ok(read),
        Err(e) => e,
    };
    let mut mended = arguments;
    for (name, value) in &mut mended {
        let wants = &schema.get("properties").unwrap_or(&Value::Null)[name.as_str()]["type"];
        let Some(wants) = wants.as_str() else {
            continue;
        };
        if let Value::String(text) = value {
            match (wants, serde_json::from_str::<Value>(text)) {
                ("string", _) => {}
                (_, Ok(meant)) => *value = meant,
                ("array", Err(_)) => *value = Value::Array(vec![Value::String(text.clone())]),
                _ => {}
            }
        }
    }
    serde_json::from_value(Value::Object(mended)).map_err(|_| {
        Fail::Told(format!(
            "The arguments don't fit: {}.",
            crate::text::line(&first.to_string(), 300)
        ))
    })
}
