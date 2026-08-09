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
    present_to(&mut writer, kind, experimental, source, json)
}

pub fn present_to<W: Write>(
    writer: &mut W,
    kind: &str,
    experimental: bool,
    source: &Value,
    json: bool,
) -> Result<()> {
    if json {
        serde_json::to_writer(&mut *writer, &envelope(kind, experimental, source))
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
    match kind {
        "overview" => render_overview(source, &mut output),
        "accounts" => render_accounts(source, &mut output),
        "positions" => render_positions(source, &mut output),
        "transactions" => render_transactions(source, &mut output),
        "stock-quote" => render_quote(source, &mut output),
        "orders" => render_orders(source, &mut output),
        "order" => render_order(source, &mut output),
        _ => render_value(source, 0, &mut output),
    }
    if !output.ends_with('\n') {
        output.push('\n');
    }
    output
}

#[derive(Clone, Copy)]
struct Column {
    title: &'static str,
    paths: &'static [&'static str],
    prefix: Option<&'static str>,
}

const fn column(title: &'static str, paths: &'static [&'static str]) -> Column {
    Column {
        title,
        paths,
        prefix: None,
    }
}

const fn reference_column(
    title: &'static str,
    paths: &'static [&'static str],
    prefix: &'static str,
) -> Column {
    Column {
        title,
        paths,
        prefix: Some(prefix),
    }
}

const ACCOUNT_COLUMNS: &[Column] = &[
    column("Name", &["name", "accountName"]),
    column("Type", &["accountTypeName", "accountType", "type"]),
    column(
        "Available",
        &[
            "availableForPurchase",
            "buyingPower.value",
            "buyingPower.amount",
        ],
    ),
    column("Value", &["totalValue.value", "totalValue.amount"]),
    column("Status", &["status"]),
    reference_column("Reference", &["urlParameterId"], "account-url:"),
];

const POSITION_COLUMNS: &[Column] = &[
    column(
        "Instrument",
        &[
            "instrumentName",
            "name",
            "orderbook.name",
            "instrument.name",
        ],
    ),
    column("Account", &["accountName", "account.name"]),
    column("Quantity", &["volume", "quantity", "balance"]),
    column(
        "Price",
        &["lastPrice", "price", "quote.last", "marketPrice"],
    ),
    column(
        "Value",
        &["marketValue", "value.value", "value", "currentValue"],
    ),
    column(
        "Result",
        &["profit", "result", "development", "returnValue"],
    ),
    column(
        "Result %",
        &[
            "profitPercent",
            "resultPercent",
            "developmentPercent",
            "returnPercent",
        ],
    ),
];

const TRANSACTION_COLUMNS: &[Column] = &[
    column(
        "Date",
        &["date", "transactionDate", "bookingDate", "tradeDate"],
    ),
    column("Account", &["accountName", "account.name", "account"]),
    column("Type", &["type", "transactionType"]),
    column(
        "Description",
        &["description", "name", "instrumentName", "text"],
    ),
    column(
        "Amount",
        &["amount", "amount.value", "value", "value.value"],
    ),
    column(
        "Currency",
        &["currency", "currencyCode", "amount.unit", "value.unit"],
    ),
];

const ORDER_COLUMNS: &[Column] = &[
    column("ID", &["orderId", "id"]),
    column("Instrument", &["instrumentName", "name", "orderbook.name"]),
    column("Side", &["side", "orderType", "type"]),
    column("State", &["status", "orderStatus", "state"]),
    column(
        "Filled",
        &["filledVolume", "filledQuantity", "volumeFilled"],
    ),
    column("Quantity", &["volume", "quantity", "totalVolume"]),
    column("Limit", &["price", "limitPrice"]),
    column("Account", &["accountName", "account.name"]),
];

fn render_overview(source: &Value, output: &mut String) {
    let accounts = lookup(source, "accounts")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let loans = lookup(source, "loans")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let _ = writeln!(output, "Accounts: {}", accounts.len());
    let _ = writeln!(output, "Loans: {loans}");
    if accounts.is_empty() {
        output.push_str("No accounts\n");
    } else {
        output.push('\n');
        render_focused_table(accounts, ACCOUNT_COLUMNS, output);
    }
}

fn render_accounts(source: &Value, output: &mut String) {
    let accounts = source.as_array().map(Vec::as_slice).unwrap_or_default();
    if accounts.is_empty() {
        output.push_str("No accounts\n");
    } else {
        render_focused_table(accounts, ACCOUNT_COLUMNS, output);
    }
}

fn render_positions(source: &Value, output: &mut String) {
    let sections = [
        ("Held instruments", "withOrderbook"),
        ("Other positions", "withoutOrderbook"),
        ("Cash", "cashPositions"),
    ];
    let mut rendered = false;
    for (title, path) in sections {
        let Some(items) = lookup(source, path).and_then(Value::as_array) else {
            continue;
        };
        if items.is_empty() {
            continue;
        }
        if rendered {
            output.push('\n');
        }
        let _ = writeln!(output, "{title}");
        render_focused_table(items, POSITION_COLUMNS, output);
        rendered = true;
    }
    if !rendered {
        output.push_str("No positions\n");
    }
}

fn render_transactions(source: &Value, output: &mut String) {
    let transactions = lookup(source, "transactions")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    if let Some(count) = lookup(source, "transactionsAfterFiltering").and_then(Value::as_u64) {
        let _ = writeln!(output, "Matched: {count}");
    }
    if transactions.is_empty() {
        output.push_str("No transactions\n");
    } else {
        render_focused_table(transactions, TRANSACTION_COLUMNS, output);
    }
}

fn render_quote(source: &Value, output: &mut String) {
    const FIELDS: &[(&str, &[&str])] = &[
        ("Last", &["last"]),
        ("Bid", &["buy", "bid"]),
        ("Ask", &["sell", "ask"]),
        ("Change", &["change"]),
        ("Change %", &["changePercent"]),
        ("High", &["highest", "high"]),
        ("Low", &["lowest", "low"]),
        ("Volume", &["totalVolumeTraded", "volume"]),
        ("Updated", &["updated", "timeOfLast"]),
        ("Real time", &["isRealTime"]),
    ];
    render_focused_fields(source, FIELDS, output);
}

fn render_orders(source: &Value, output: &mut String) {
    let sections = [
        ("Active orders", "orders"),
        ("Fund orders", "fundOrders"),
        ("Cancelled orders", "cancelledOrders"),
    ];
    let mut rendered = false;
    for (title, path) in sections {
        let Some(items) = lookup(source, path).and_then(Value::as_array) else {
            continue;
        };
        if items.is_empty() {
            continue;
        }
        if rendered {
            output.push('\n');
        }
        let _ = writeln!(output, "{title}");
        render_focused_table(items, ORDER_COLUMNS, output);
        rendered = true;
    }
    if !rendered {
        output.push_str("No orders\n");
    }
}

fn render_order(source: &Value, output: &mut String) {
    const FIELDS: &[(&str, &[&str])] = &[
        ("ID", &["orderId", "id"]),
        ("Instrument", &["instrumentName", "name", "orderbook.name"]),
        ("Side", &["side", "orderType", "type"]),
        ("State", &["status", "orderStatus", "state"]),
        (
            "Filled",
            &["filledVolume", "filledQuantity", "volumeFilled"],
        ),
        ("Quantity", &["volume", "quantity", "totalVolume"]),
        ("Limit", &["price", "limitPrice"]),
        ("Account", &["accountName", "account.name"]),
        ("Valid until", &["validUntil"]),
    ];
    render_focused_fields(source, FIELDS, output);
}

fn render_focused_fields(source: &Value, fields: &[(&str, &[&str])], output: &mut String) {
    let mut rendered = false;
    for (title, paths) in fields {
        if let Some(value) = lookup_first(source, paths) {
            let _ = writeln!(output, "{title}: {}", scalar_text(value));
            rendered = true;
        }
    }
    if !rendered {
        output.push_str("No data\n");
    }
}

fn render_focused_table(values: &[Value], columns: &[Column], output: &mut String) {
    let rows = values
        .iter()
        .map(|value| {
            columns
                .iter()
                .map(|column| {
                    lookup_first(value, column.paths).map_or_else(
                        || "—".to_owned(),
                        |value| {
                            let text = scalar_text(value);
                            column
                                .prefix
                                .filter(|_| !text.is_empty() && text != "—")
                                .map_or(text.clone(), |prefix| format!("{prefix}{text}"))
                        },
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    render_rows(columns.iter().map(|column| column.title), rows, 0, output);
}

fn lookup_first<'a>(value: &'a Value, paths: &[&str]) -> Option<&'a Value> {
    paths
        .iter()
        .find_map(|path| lookup(value, path).filter(|value| !value.is_null()))
}

fn lookup<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.')
        .try_fold(value, |value, part| value.as_object()?.get(part))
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
    let headings = columns
        .iter()
        .map(|column| heading(column))
        .collect::<Vec<_>>();
    render_rows(headings.iter().map(String::as_str), rows, depth, output);
}

fn render_rows<'a>(
    columns: impl Iterator<Item = &'a str>,
    rows: Vec<Vec<String>>,
    depth: usize,
    output: &mut String,
) {
    let columns = columns.collect::<Vec<_>>();
    let widths = columns
        .iter()
        .enumerate()
        .map(|(index, column)| {
            rows.iter()
                .map(|row| row[index].chars().count())
                .max()
                .unwrap_or_default()
                .max(column.chars().count())
                .min(32)
        })
        .collect::<Vec<_>>();
    let prefix = indent(depth);
    output.push_str(&prefix);
    for (index, column) in columns.iter().enumerate() {
        if index > 0 {
            output.push_str("  ");
        }
        output.push_str(&pad(column, widths[index]));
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
        let rendered = render_human("sample-list", &source);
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

    #[test]
    fn core_account_and_position_views_use_cli_owned_columns() {
        let accounts = json!([{
            "name": "Long-term ISK",
            "accountTypeName": "ISK",
            "availableForPurchase": 1250.50,
            "urlParameterId": "a-17",
            "wireOnly": "do not show"
        }]);
        let rendered = render_human("accounts", &accounts);
        assert!(rendered.contains("Name"));
        assert!(rendered.contains("Available"));
        assert!(rendered.contains("account-url:a-17"));
        assert!(!rendered.contains("wireOnly"));
        assert!(!rendered.contains("Wire only"));

        let positions = json!({
            "withOrderbook": [{
                "instrumentName": "Volvo B",
                "accountName": "Long-term ISK",
                "volume": 12,
                "lastPrice": 315.4,
                "marketValue": 3784.8,
                "profitPercent": 7.2,
                "wireOnly": "do not show"
            }],
            "withoutOrderbook": [],
            "cashPositions": []
        });
        let rendered = render_human("positions", &positions);
        assert!(rendered.contains("Instrument"));
        assert!(rendered.contains("Quantity"));
        assert!(rendered.contains("Result %"));
        assert!(rendered.contains("Volvo B"));
        assert!(!rendered.contains("wireOnly"));
    }

    #[test]
    fn core_transaction_quote_and_order_views_hide_unknown_wire_fields() {
        let transactions = json!({
            "transactionsAfterFiltering": 1,
            "transactions": [{
                "transactionDate": "2026-08-09",
                "accountName": "ISK",
                "transactionType": "BUY",
                "description": "Volvo B",
                "amount": -1000,
                "currency": "SEK",
                "wireOnly": "do not show"
            }]
        });
        let rendered = render_human("transactions", &transactions);
        assert!(rendered.contains("Matched: 1"));
        assert!(rendered.contains("Description"));
        assert!(rendered.contains("Volvo B"));
        assert!(!rendered.contains("wireOnly"));

        let quote = json!({
            "last": 315.4,
            "buy": 315.3,
            "sell": 315.5,
            "changePercent": 1.2,
            "isRealTime": true,
            "wireOnly": "do not show"
        });
        let rendered = render_human("stock-quote", &quote);
        assert!(rendered.contains("Bid: 315.3"));
        assert!(rendered.contains("Ask: 315.5"));
        assert!(rendered.contains("Real time: yes"));
        assert!(!rendered.contains("wireOnly"));

        let orders = json!({
            "orders": [{
                "orderId": "o-1",
                "instrumentName": "Volvo B",
                "side": "BUY",
                "status": "ACTIVE",
                "filledVolume": 2,
                "volume": 10,
                "price": 315,
                "accountName": "ISK",
                "wireOnly": "do not show"
            }],
            "fundOrders": [],
            "cancelledOrders": []
        });
        let rendered = render_human("orders", &orders);
        assert!(rendered.contains("Active orders"));
        assert!(rendered.contains("Filled"));
        assert!(rendered.contains("o-1"));
        assert!(!rendered.contains("wireOnly"));
    }
}
