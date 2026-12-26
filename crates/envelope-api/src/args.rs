use std::collections::HashMap;

use serde::de::DeserializeOwned;
use serde_json::value::RawValue;

use crate::CallError;

/// The arguments given to a command, by name, each read as its command takes
/// it. Ones the command does not know are left alone.
pub(crate) struct Given<'a> {
    command: &'static str,
    values: HashMap<String, &'a RawValue>,
}

impl<'a> Given<'a> {
    /// `args`: a JSON object, or nothing (also `null`) for a command without
    /// arguments.
    pub fn parse(command: &'static str, args: &'a str) -> Result<Given<'a>, CallError> {
        let values: Option<HashMap<String, &RawValue>> = match args.trim() {
            "" => None,
            args => serde_json::from_str(args).map_err(|e| {
                CallError::invalid(format!("The arguments of {command} are not an object: {e}"))
            })?,
        };
        Ok(Given {
            command,
            values: values.unwrap_or_default(),
        })
    }

    /// The argument the command calls `name`. One left out is null, which is
    /// what the optional ones take.
    pub fn arg<T: DeserializeOwned>(&self, name: &str) -> Result<T, CallError> {
        let name = camel_case(name);
        let command = self.command;
        match self.values.get(&name) {
            Some(value) => serde_json::from_str(value.get())
                .map_err(|e| CallError::invalid(format!("{command} cannot take this {name}: {e}"))),
            None => serde_json::from_str("null")
                .map_err(|_| CallError::invalid(format!("{command} needs {name}."))),
        }
    }
}

/// `thread_ids` as the interface writes it: `threadIds`.
pub(crate) fn camel_case(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut upper = false;
    for c in name.chars() {
        if c == '_' {
            upper = true;
        } else if std::mem::take(&mut upper) {
            out.extend(c.to_uppercase());
        } else {
            out.push(c);
        }
    }
    out
}
