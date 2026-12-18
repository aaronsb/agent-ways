// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The document formats the driver reads and writes: JSON with key order
//! kept, and TOML through `toml_edit`, which keeps the user's comments and
//! layout outside what the driver changes.
//!
//! Every format offers the same operations over JSON pointers ([`Doc::get`],
//! [`Doc::set`], [`Doc::remove`]) and a JSON view of the whole document
//! ([`Doc::view`]) for the merge and the audit. A harness that needs another
//! format, such as JSON with comments, adds a variant here once.

use crate::pointer;
use crate::Error;
use harness_api::activation::Format;
use serde_json::{Map, Value};
use std::path::Path;

/// One document as read.
#[derive(Clone, Debug)]
pub enum Doc {
    Json(Value),
    Toml(toml_edit::DocumentMut),
}

impl Doc {
    /// Parse `text` in `format`. Empty text reads as an empty document.
    pub fn parse(format: Format, text: &str, path: &Path) -> Result<Doc, Error> {
        match format {
            Format::Json if text.trim().is_empty() => Ok(Doc::Json(Value::Object(Map::new()))),
            Format::Json => serde_json::from_str(text).map(Doc::Json).map_err(|e| Error(format!("parsing {}: {e}", path.display()))),
            Format::Toml => text.parse::<toml_edit::DocumentMut>().map(Doc::Toml).map_err(|e| Error(format!("parsing {}: {e}", path.display()))),
        }
    }

    /// The text of the document, as it would be written: JSON pretty
    /// printed with no newline after it, as the settings merge writes it.
    pub fn render(&self) -> String {
        match self {
            Doc::Json(v) => serde_json::to_string_pretty(v).unwrap_or_default(),
            Doc::Toml(d) => d.to_string(),
        }
    }

    /// The whole document as JSON.
    pub fn view(&self) -> Value {
        match self {
            Doc::Json(v) => v.clone(),
            Doc::Toml(d) => table_to_json(d.as_table()),
        }
    }

    pub fn get(&self, ptr: &str) -> Option<Value> {
        match self {
            Doc::Json(v) => pointer::get(v, ptr).cloned(),
            Doc::Toml(d) => toml_get(d.as_item(), &pointer::segments(ptr)),
        }
    }

    /// Set the value at `ptr`. A TOML value equal to what is there already
    /// is left untouched, with its comments; an array keeps the elements it
    /// already holds that the new one keeps.
    pub fn set(&mut self, ptr: &str, value: Value) {
        match self {
            Doc::Json(v) => pointer::set(v, ptr, value),
            Doc::Toml(d) => {
                if toml_get(d.as_item(), &pointer::segments(ptr)).as_ref() == Some(&value) {
                    return;
                }
                toml_set(d.as_item_mut(), &pointer::segments(ptr), value);
            }
        }
    }

    pub fn remove(&mut self, ptr: &str) {
        match self {
            Doc::Json(v) => {
                pointer::remove(v, ptr);
            }
            Doc::Toml(d) => toml_remove(d.as_item_mut(), &pointer::segments(ptr)),
        }
    }
}

/// The value at `segs` under `item`, as JSON. Past an index into an array,
/// the rest of the pointer reads the element's JSON view.
fn toml_get(item: &toml_edit::Item, segs: &[String]) -> Option<Value> {
    let Some((first, rest)) = segs.split_first() else { return Some(item_to_json(item)) };
    if let Some(t) = item.as_table_like() {
        return toml_get(t.get(first)?, rest);
    }
    let element = if let Some(a) = item.as_array_of_tables() {
        table_to_json(a.get(first.parse::<usize>().ok()?)? as &dyn toml_edit::TableLike)
    } else {
        value_to_json(item.as_array()?.get(first.parse::<usize>().ok()?)?)
    };
    let rest: String = rest.iter().map(|s| pointer::child("", s)).collect();
    pointer::get(&element, &rest).cloned()
}

fn toml_set(item: &mut toml_edit::Item, segs: &[String], value: Value) {
    let Some((first, rest)) = segs.split_first() else {
        *item = json_to_item(&value, false);
        return;
    };
    if !item.is_table_like() {
        *item = toml_edit::Item::Table(toml_edit::Table::new());
    }
    let inline = item.as_inline_table().is_some();
    let table = item.as_table_like_mut().expect("table-like");
    if rest.is_empty() {
        let new = match table.get(first) {
            Some(old) => merge_array(old, &value).unwrap_or_else(|| json_to_item(&value, inline)),
            None => json_to_item(&value, inline),
        };
        table.insert(first, new);
        return;
    }
    if table.get(first).is_none_or(|i| !i.is_table_like()) {
        let fresh = if inline { toml_edit::Item::Value(toml_edit::Value::InlineTable(toml_edit::InlineTable::new())) } else { implicit_table() };
        table.insert(first, fresh);
    }
    toml_set(table.get_mut(first).expect("inserted"), rest, value);
}

/// A table that prints no header of its own while it holds only tables.
fn implicit_table() -> toml_edit::Item {
    let mut t = toml_edit::Table::new();
    t.set_implicit(true);
    toml_edit::Item::Table(t)
}

/// `value` as an array that reuses the elements of `old` it keeps, so their
/// comments stay; `None` unless both are arrays of values.
fn merge_array(old: &toml_edit::Item, value: &Value) -> Option<toml_edit::Item> {
    let old = old.as_array()?;
    let new = value.as_array()?;
    let mut out = toml_edit::Array::new();
    let mut pool: Vec<&toml_edit::Value> = old.iter().collect();
    for v in new {
        match pool.iter().position(|o| value_to_json(o) == *v) {
            Some(i) => out.push_formatted(pool.remove(i).clone()),
            None => out.push(json_to_value(v)),
        }
    }
    if out.len() == old.len() {
        out.set_trailing(old.trailing().clone());
        out.set_trailing_comma(old.trailing_comma());
    }
    Some(toml_edit::Item::Value(toml_edit::Value::Array(out)))
}

fn toml_remove(item: &mut toml_edit::Item, segs: &[String]) {
    let Some((first, rest)) = segs.split_first() else { return };
    if let Some(t) = item.as_table_like_mut() {
        remove_in_table(t, first, rest);
    } else if let Some(a) = item.as_array_of_tables_mut() {
        let Some(i) = first.parse::<usize>().ok().filter(|i| *i < a.len()) else { return };
        match rest.split_first() {
            None => a.remove(i),
            Some((next, rest)) => remove_in_table(a.get_mut(i).expect("in range"), next, rest),
        }
    } else if let (Some(a), true) = (item.as_array_mut(), rest.is_empty()) {
        if let Some(i) = first.parse::<usize>().ok().filter(|i| *i < a.len()) {
            a.remove(i);
        }
    }
}

fn remove_in_table(t: &mut dyn toml_edit::TableLike, key: &str, rest: &[String]) {
    if rest.is_empty() {
        t.remove(key);
    } else if let Some(child) = t.get_mut(key) {
        toml_remove(child, rest);
    }
}

fn table_to_json(t: &dyn toml_edit::TableLike) -> Value {
    Value::Object(t.iter().map(|(k, v)| (k.to_string(), item_to_json(v))).collect())
}

fn item_to_json(item: &toml_edit::Item) -> Value {
    match item {
        toml_edit::Item::None => Value::Null,
        toml_edit::Item::Value(v) => value_to_json(v),
        toml_edit::Item::Table(t) => table_to_json(t),
        toml_edit::Item::ArrayOfTables(a) => Value::Array(a.iter().map(|t| table_to_json(t)).collect()),
    }
}

fn value_to_json(v: &toml_edit::Value) -> Value {
    match v {
        toml_edit::Value::String(s) => Value::String(s.value().clone()),
        toml_edit::Value::Integer(i) => Value::from(*i.value()),
        toml_edit::Value::Float(f) => serde_json::Number::from_f64(*f.value()).map_or(Value::Null, Value::Number),
        toml_edit::Value::Boolean(b) => Value::Bool(*b.value()),
        toml_edit::Value::Datetime(d) => Value::String(d.value().to_string()),
        toml_edit::Value::Array(a) => Value::Array(a.iter().map(value_to_json).collect()),
        toml_edit::Value::InlineTable(t) => table_to_json(t),
    }
}

/// `value` as a TOML item: an object as a table (an inline table under an
/// inline table), an array whose elements are all objects as an array of
/// tables, anything else as a value. TOML has no null; a null becomes an
/// empty string.
fn json_to_item(value: &Value, inline: bool) -> toml_edit::Item {
    match value {
        Value::Object(m) if !inline => {
            let mut t = toml_edit::Table::new();
            for (k, v) in m {
                t.insert(k, json_to_item(v, false));
            }
            toml_edit::Item::Table(t)
        }
        Value::Array(a) if !inline && !a.is_empty() && a.iter().all(Value::is_object) => {
            let mut out = toml_edit::ArrayOfTables::new();
            for v in a {
                if let toml_edit::Item::Table(t) = json_to_item(v, false) {
                    out.push(t);
                }
            }
            toml_edit::Item::ArrayOfTables(out)
        }
        other => toml_edit::Item::Value(json_to_value(other)),
    }
}

fn json_to_value(value: &Value) -> toml_edit::Value {
    match value {
        Value::Null => toml_edit::Value::from(""),
        Value::Bool(b) => toml_edit::Value::from(*b),
        Value::Number(n) => match n.as_i64() {
            Some(i) => toml_edit::Value::from(i),
            None => toml_edit::Value::from(n.as_f64().unwrap_or_default()),
        },
        Value::String(s) => toml_edit::Value::from(s.as_str()),
        Value::Array(a) => toml_edit::Value::Array(a.iter().map(json_to_value).collect()),
        Value::Object(m) => {
            let mut t = toml_edit::InlineTable::new();
            for (k, v) in m {
                t.insert(k, json_to_value(v));
            }
            toml_edit::Value::InlineTable(t)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const USER: &str = "# my settings\nmodel = \"x\" # keep me\n\n[mcp_servers.mine]\ncommand = \"/usr/bin/mine\"\nargs = [\"a\", # the first\n  \"b\"]\n";

    fn toml(text: &str) -> Doc {
        Doc::parse(Format::Toml, text, Path::new("c.toml")).unwrap()
    }

    #[test]
    fn a_toml_edit_keeps_every_comment_outside_it() {
        let mut d = toml(USER);
        d.set("/plugins/ours@market/enabled", json!(true));
        let text = d.render();
        assert!(text.starts_with(USER), "the user's text is untouched:\n{text}");
        assert!(text.contains("[plugins.\"ours@market\"]\nenabled = true"), "{text}");
        d.remove("/plugins/ours@market");
        d.remove("/plugins");
        assert_eq!(d.render(), USER);
    }

    #[test]
    fn a_toml_array_keeps_the_elements_it_already_had() {
        let mut d = toml(USER);
        d.set("/mcp_servers/mine/args", json!(["a", "b", "c"]));
        let text = d.render();
        assert!(text.contains("\"a\", # the first"), "{text}");
        assert_eq!(d.get("/mcp_servers/mine/args"), Some(json!(["a", "b", "c"])));
        let same = toml(USER);
        let mut unchanged = same.clone();
        unchanged.set("/mcp_servers/mine/args", json!(["a", "b"]));
        assert_eq!(unchanged.render(), USER, "an equal value is not rewritten");
    }

    #[test]
    fn a_toml_view_reads_tables_arrays_and_scalars() {
        let d = toml("a = 1\n[[h.Stop]]\ncommand = \"x\"\n[t]\nf = 1.5\nb = true\n");
        assert_eq!(d.view(), json!({"a": 1, "h": {"Stop": [{"command": "x"}]}, "t": {"f": 1.5, "b": true}}));
        assert_eq!(d.get("/h/Stop/0/command"), Some(json!("x")));
    }

    #[test]
    fn json_keeps_key_order_and_reads_empty_as_an_object() {
        let mut d = Doc::parse(Format::Json, "{\"z\": 1, \"a\": 2}", Path::new("s.json")).unwrap();
        d.set("/m", json!(3));
        assert_eq!(d.render(), "{\n  \"z\": 1,\n  \"a\": 2,\n  \"m\": 3\n}");
        assert_eq!(Doc::parse(Format::Json, "  ", Path::new("s.json")).unwrap().view(), json!({}));
        assert!(Doc::parse(Format::Json, "{", Path::new("s.json")).is_err());
    }
}
