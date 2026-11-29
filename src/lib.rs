#![recursion_limit = "256"]

mod aggregate;
mod collections;
mod connection;
mod count;
mod delete;
mod distinct;
mod ejson;
mod find;
mod insert;
mod params;
mod update;

use std::fmt::Display;

use modular_agent_core::Error;

pub(crate) static CATEGORY: &str = "DB/MongoDB";

pub(crate) static PORT_VALUE: &str = "value";
pub(crate) static PORT_ARRAY: &str = "array";
pub(crate) static PORT_OBJECT: &str = "object";

pub(crate) static CONFIG_CONNECTION: &str = "connection";

// Each of these names both a config and the request key that fills it in when
// the config is left empty.
pub(crate) static KEY_DATABASE: &str = "database";
pub(crate) static KEY_COLLECTION: &str = "collection";
pub(crate) static KEY_FILTER: &str = "filter";

pub(crate) static CONFIG_UPSERT: &str = "upsert";
pub(crate) static CONFIG_ALLOW_EMPTY_FILTER: &str = "allow_empty_filter";

/// A request or config problem. `Error::InvalidValue` renders as
/// "Invalid {0} value", so the subject comes first and the reason goes in
/// parentheses to keep the sentence readable.
pub(crate) fn invalid(subject: &str, reason: impl Display) -> Error {
    Error::InvalidValue(format!("'{subject}' ({reason})"))
}

pub(crate) fn io_err(op: &str, e: impl Display) -> Error {
    Error::IoError(format!("MongoDB {op} error: {e}"))
}
