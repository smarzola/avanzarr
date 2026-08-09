use std::{
    fmt::Write as _,
    io::{self, Write},
};

use serde::Serialize;
use serde_json::Value;

use crate::{Error, Result};

pub const OUTPUT_SCHEMA_VERSION: u8 = 1;

#[derive(Debug, Serialize)]
pub struct Envelope<'a> {
    pub schema_version: u8,
    pub kind: &'a str,
    pub experimental: bool,
    pub source: &'a Value,
}

#[must_use]
pub const fn envelope<'a>(kind: &'a str, experimental: bool, source: &'a Value) -> Envelope<'a> {
    Envelope {
        schema_version: OUTPUT_SCHEMA_VERSION,
        kind,
        experimental,
        source,
    }
}

pub fn present(kind: &str, experimental: bool, source: &Value, json: bool) -> Result<()> {
    let stdout = io::stdout();
    let mut writer = stdout.lock();
    if json {
        serde_json::to_writer(&mut writer, &envelope(kind, experimental, source))
            .map_err(|error| Error::Io(io::Error::other(error)))?;
        writer.write_all(b"\n").map_err(Error::Io)
    } else {
        writer
            .write_all(render_human(kind, source).as_bytes())
            .map_err(Error::Io)
    }
}

#[must_use]
pub fn render_human(kind: &str, source: &Value) -> String {
    let mut output = String::new();
    output.push_str(&heading(kind));
    output.push('\n');
    render_value(source, 0, &mut output);
    if !output.ends_with('\n') {
        output.push('\n');
    }
    output
}

fn render_value(value: &Value, depth: usize, output: &mut String) {
    match value {
        Value::Object(object) => render_object(object, depth, output),
        Value::Array(values) => render_array(values, depth, output),
        Value::Null => output.push_str("No data\n"),
        scalar => {
            output.push_str(&indent(depth));
            output.push_str(&scalar_text(scalar));
            output.push('\n');
        }
    }
}

fn render_object(object: &serde_json::Map<String, Value>, depth: usize, output: &mut String) {
    if object.is_empty() {
        output.push_str(&indent(depth));
        output.push_str("No data\n");
        return;
    }
    for (key, value) in object {
        match value {
            Value::Object(_) | Value::Array(_) => {
                output.push_str(&indent(depth));
                output.push_str(&heading(key));
                output.push_str(":\n");
                render_value(value, depth + 1, output);
            }
            scalar => {
                output.push_str(&indent(depth));
                output.push_str(&heading(key));
                output.push_str(": ");
                output.push_str(&scalar_text(scalar));
                output.push('\n');
            }
        }
    }
}

fn render_array(values: &[Value], depth: usize, output: &mut String) {
    if values.is_empty() {
        output.push_str(&indent(depth));
        output.push_str("No items\n");
        return;
    }
    if let Some(columns) = flat_columns(values) {
        render_table(values, &columns, depth, output);
        return;
    }
    for (index, value) in values.iter().enumerate() {
        output.push_str(&indent(depth));
        let _ = writeln!(output, "{}.", index + 1);
        render_value(value, depth + 1, output);
    }
}

fn flat_columns(values: &[Value]) -> Option<Vec<String>> {
    let mut columns = Vec::<String>::new();
    for value in values {
        let object = value.as_object()?;
        for (key, cell) in object {
            if matches!(cell, Value::Object(_) | Value::Array(_)) {
                continue;
            }
            if !columns.iter().any(|column| column == key) {
                columns.push(key.clone());
            }
        }
    }
    if columns.is_empty() {
        None
    } else {
        columns.truncate(8);
        Some(columns)
    }
}

fn render_table(values: &[Value], columns: &[String], depth: usize, output: &mut String) {
    let rows = values
        .iter()
        .filter_map(Value::as_object)
        .map(|object| {
            columns
                .iter()
                .map(|column| object.get(column).map_or_else(String::new, scalar_text))
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let widths = columns
        .iter()
        .enumerate()
        .map(|(index, column)| {
            rows.iter()
                .map(|row| row[index].chars().count())
                .max()
                .unwrap_or_default()
                .max(heading(column).chars().count())
                .min(32)
        })
        .collect::<Vec<_>>();
    let prefix = indent(depth);
    output.push_str(&prefix);
    for (index, column) in columns.iter().enumerate() {
        if index > 0 {
            output.push_str("  ");
        }
        output.push_str(&pad(&heading(column), widths[index]));
    }
    output.push('\n');
    output.push_str(&prefix);
    for (index, width) in widths.iter().enumerate() {
        if index > 0 {
            output.push_str("  ");
        }
        output.push_str(&"-".repeat(*width));
    }
    output.push('\n');
    for row in rows {
        output.push_str(&prefix);
        for (index, cell) in row.iter().enumerate() {
            if index > 0 {
                output.push_str("  ");
            }
            output.push_str(&pad(cell, widths[index]));
        }
        output.push('\n');
    }
}

fn pad(value: &str, width: usize) -> String {
    let shortened = if value.chars().count() > width {
        let mut value = value
            .chars()
            .take(width.saturating_sub(1))
            .collect::<String>();
        value.push('…');
        value
    } else {
        value.to_owned()
    };
    format!("{shortened:width$}")
}

fn scalar_text(value: &Value) -> String {
    match value {
        Value::Null => "—".into(),
        Value::Bool(value) => {
            if *value {
                "yes".into()
            } else {
                "no".into()
            }
        }
        Value::Number(value) => value.to_string(),
        Value::String(value) => sanitize_terminal(value),
        Value::Array(_) | Value::Object(_) => "…".into(),
    }
}

fn heading(value: &str) -> String {
    let mut output = String::new();
    let mut previous_lowercase = false;
    for character in sanitize_terminal(value).chars() {
        if character == '-' || character == '_' {
            output.push(' ');
            previous_lowercase = false;
        } else if character.is_uppercase() && previous_lowercase {
            output.push(' ');
            output.push(character.to_ascii_lowercase());
            previous_lowercase = false;
        } else {
            output.push(character);
            previous_lowercase = character.is_lowercase() || character.is_ascii_digit();
        }
    }
    let mut characters = output.chars();
    characters.next().map_or_else(String::new, |first| {
        first.to_uppercase().collect::<String>() + characters.as_str()
    })
}

#[must_use]
pub fn sanitize_terminal(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    for character in value.chars() {
        if character.is_control() {
            let _ = write!(output, "\\u{{{:x}}}", u32::from(character));
        } else {
            output.push(character);
        }
    }
    output
}

fn indent(depth: usize) -> String {
    "  ".repeat(depth)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn envelope_has_one_central_versioned_shape() {
        let source = json!({"value": 1});
        let value = serde_json::to_value(envelope("sample", true, &source)).unwrap();
        assert_eq!(value["schema_version"], 1);
        assert_eq!(value["kind"], "sample");
        assert_eq!(value["experimental"], true);
        assert_eq!(value["source"]["value"], 1);
    }

    #[test]
    fn flat_arrays_render_as_tables() {
        let source = json!([
            {"name": "First", "value": 1},
            {"name": "Second", "value": 2}
        ]);
        let rendered = render_human("positions", &source);
        assert!(rendered.contains("Name"));
        assert!(rendered.contains("First"));
        assert!(!rendered.contains('{'));
    }

    #[test]
    fn nested_objects_render_as_labeled_sections() {
        let source = json!({"accountName": "ISK", "balance": {"amount": "100"}});
        let rendered = render_human("account", &source);
        assert!(rendered.contains("Account name: ISK"));
        assert!(rendered.contains("Balance:"));
        assert!(rendered.contains("Amount: 100"));
    }

    #[test]
    fn human_output_never_emits_terminal_control_characters() {
        let source = json!({"message": "safe\u{1b}[31m\u{7}text\nnext"});
        let rendered = render_human("message", &source);
        assert!(!rendered.contains('\u{1b}'));
        assert!(!rendered.contains('\u{7}'));
        assert!(rendered.contains("\\u{1b}[31m\\u{7}text\\u{a}next"));
    }
}
