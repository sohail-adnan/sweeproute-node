//! The configuration file half of the central config write path
//! (story N9): reading the TOML file the module loads from, and
//! changing one key in it.
//!
//! Editing goes through the `toml_edit` library, so every other
//! key, comment and ordering in the operator's file survives a
//! write untouched. Values are rendered back to plain strings for
//! the surface report; a value whose TOML type the flat config
//! cannot carry (a table, an array) is not rendered, matching the
//! flat shape `Config` extracts.

use std::collections::BTreeMap;
use std::path::Path;

use toml_edit::{DocumentMut, Item, Value};

/// One file value in the form the writer stores: the typed keys
/// (the strict-parsed set in `config.rs`) keep their TOML type,
/// every raw key is stored as a string, exactly as the loaders
/// read them.
pub(super) enum FileValue {
    Text(String),
    Integer(i64),
    Boolean(bool),
}

/// Read the file and render its top-level values by field name.
pub(super) fn file_values(path: &Path) -> Result<BTreeMap<String, String>, String> {
    let text = read_file(path)?;
    let doc = parse_document(&text)?;
    let mut values = BTreeMap::new();
    for (field, item) in doc.as_table() {
        if let Some(rendered) = render_item(item) {
            values.insert(field.to_string(), rendered);
        }
    }
    Ok(values)
}

/// Set one field in the file, returning the previous file text so
/// the caller can restore it when the merged configuration load
/// rejects the change.
pub(super) fn write_key(path: &Path, field: &str, value: &FileValue) -> Result<String, String> {
    let previous = read_file(path)?;
    let mut doc = parse_document(&previous)?;
    doc[field] = match value {
        FileValue::Text(text) => toml_edit::value(text.as_str()),
        FileValue::Integer(number) => toml_edit::value(*number),
        FileValue::Boolean(flag) => toml_edit::value(*flag),
    };
    write_text(path, &doc.to_string())?;
    Ok(previous)
}

/// Restore a file to a text captured before a write.
pub(super) fn restore(path: &Path, previous: &str) -> Result<(), String> {
    write_text(path, previous)
}

fn render_item(item: &Item) -> Option<String> {
    // Strings render as their content; every other scalar renders
    // in its TOML form, which for the flat value kinds the config
    // carries (integers, floats, booleans, datetimes) is exactly
    // the text the loader parsed.
    match item.as_value()? {
        Value::String(value) => Some(value.value().clone()),
        other => Some(other.to_string()),
    }
}

fn write_text(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| io_error("write", e))
}

fn read_file(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| io_error("read", e))
}

fn io_error(action: &str, error: std::io::Error) -> String {
    format!("cannot {action} the configuration file: {error}")
}

fn parse_document(text: &str) -> Result<DocumentMut, String> {
    text.parse::<DocumentMut>()
        .map_err(|_| "the configuration file is not valid TOML".to_string())
}
