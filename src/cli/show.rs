//! The output of the command line.
//!
//! Results are printed as text, with a table for a list, or as JSON with
//! `--json`. Each event is one line.

use std::io::{self, Write};

use serde_json::Value;

/// Returns `value` as text.
///
/// A string stays as it is, and null becomes an empty string. Any other value
/// becomes compact JSON.
pub fn text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// Prints the result of a command, as JSON if `json` is `true`, or else as
/// text.
///
/// As text, objects and lists are indented JSON, and null prints nothing.
pub fn result(out: &mut dyn Write, value: &Value, json: bool) -> io::Result<()> {
    match value {
        _ if json => pretty(out, value),
        Value::Null => Ok(()),
        Value::Array(_) | Value::Object(_) => pretty(out, value),
        other => writeln!(out, "{}", text(other)),
    }
}

/// Prints `value` as indented JSON.
pub fn pretty(out: &mut dyn Write, value: &Value) -> io::Result<()> {
    let text = serde_json::to_string_pretty(value).map_err(io::Error::other)?;
    writeln!(out, "{text}")
}

/// Prints the `values` of `asked` files as JSON.
///
/// This is one value if the user asked for one file, and a list for more. It
/// prints nothing if there are no values.
pub fn files(out: &mut dyn Write, mut values: Vec<Value>, asked: usize) -> io::Result<()> {
    match values.len() {
        0 => Ok(()),
        1 if asked == 1 => pretty(out, &values.remove(0)),
        _ => pretty(out, &Value::Array(values)),
    }
}

/// Prints a table with the titles `header` and the lines `rows`.
///
/// Each column is as wide as its longest cell, with two spaces between
/// columns.
pub fn table(out: &mut dyn Write, header: &[&str], rows: &[Vec<String>]) -> io::Result<()> {
    let header: Vec<String> = header.iter().map(|&title| title.to_owned()).collect();
    let lines: Vec<&Vec<String>> = std::iter::once(&header).chain(rows).collect();
    let widths: Vec<usize> = (0..header.len())
        .map(|column| {
            lines
                .iter()
                .map(|line| line.get(column).map_or(0, |cell| cell.chars().count()))
                .max()
                .unwrap_or(0)
        })
        .collect();
    for line in lines {
        let mut text = String::new();
        for (cell, width) in line.iter().zip(&widths) {
            text.push_str(cell);
            text.extend(std::iter::repeat_n(' ', width - cell.chars().count() + 2));
        }
        writeln!(out, "{}", text.trim_end())?;
    }
    Ok(())
}

/// Prints an event on one line, and flushes `out` so that a pipe receives it
/// immediately.
///
/// With `json`, the line is an object with the fields `type` and `payload`.
/// Otherwise it is the type of the event, followed by `key=value` for each
/// field of the payload.
pub fn event(out: &mut dyn Write, kind: &str, payload: &Value, json: bool) -> io::Result<()> {
    if json {
        let line = serde_json::json!({"type": kind, "payload": payload});
        writeln!(out, "{line}")?;
    } else {
        let mut line = kind.to_owned();
        if let Value::Object(fields) = payload {
            for (key, value) in fields {
                line.push_str(&format!(" {key}={}", text(value)));
            }
        }
        writeln!(out, "{line}")?;
    }
    // Each as it comes, down a pipe too.
    out.flush()
}

/// Returns the text of a table cell: a dash for null, or else the value as
/// text.
pub fn cell(value: &Value) -> String {
    match value {
        Value::Null => "-".to_owned(),
        other => text(other),
    }
}

/// Returns the mark for the front window or block: `*` if the field `front` of
/// `value` is `true`, or else an empty string.
pub fn front(value: &Value) -> String {
    if value["front"] == true { "*" } else { "" }.to_owned()
}

#[cfg(test)]
#[path = "tests/show.rs"]
mod tests;
