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
//!
//! JSON has no datetime, so a TOML datetime reads in the view as an object
//! of one key, [`DATETIME`], holding its text, and that object is written
//! back as a datetime. A datetime turned into a string is a change the
//! audit sees.

use crate::pointer;
use crate::Error;
use harness_api::activation::Format;
use serde_json::{Map, Value};
use std::path::Path;

/// The key of the object a TOML datetime reads as in the view.
pub const DATETIME: &str = "$toml-datetime";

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

    /// Set the value at `ptr`. In TOML the value is merged into what is
    /// there: each table, array of tables and array keeps every part the
    /// new value keeps, with its comments and layout, and only what differs
    /// is written.
    pub fn set(&mut self, ptr: &str, value: Value) {
        match self {
            Doc::Json(v) => pointer::set(v, ptr, value),
            Doc::Toml(d) => toml_set(d.as_item_mut(), &pointer::segments(ptr), value),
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

    /// [`Doc::remove`] for one TOML key, with the comment lines above it
    /// left in place, so they stand above what follows it or end the
    /// document. A comment on the key's own line goes with the key. Whatever
    /// can have no comment line above it, such as a key in an inline table
    /// or in JSON, is removed as [`Doc::remove`] does.
    pub fn remove_keeping_comments(&mut self, ptr: &str) {
        if let Doc::Toml(d) = self {
            let mut text = d.to_string();
            if let Some(lines) = toml_key_lines(&text, &pointer::segments(ptr)) {
                text.replace_range(lines, "");
                if let Ok(next) = text.parse() {
                    *d = next;
                    return;
                }
            }
        }
        self.remove(ptr);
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
        update(item, &value, false);
        return;
    };
    if !item.is_table_like() {
        *item = toml_edit::Item::Table(toml_edit::Table::new());
    }
    let inline = item.as_inline_table().is_some();
    let table = item.as_table_like_mut().expect("table-like");
    if rest.is_empty() {
        match table.get_mut(first) {
            Some(old) => update(old, &value, inline),
            None => {
                table.insert(first, json_to_item(&value, inline));
            }
        }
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

/// Make `item` hold `value`, keeping each part of it that already holds
/// what `value` holds there, with its comments: a table keeps its header,
/// its decor and the keys `value` keeps, in place; an array of tables and
/// an array keep each element `value` keeps. `inline` says `item` sits in
/// an inline table.
fn update(item: &mut toml_edit::Item, value: &Value, inline: bool) {
    if item_to_json(item) == *value {
        return;
    }
    match value {
        Value::Object(m) if item.is_table_like() && datetime_text(value).is_none() => {
            let inner = inline || item.as_inline_table().is_some();
            let t = item.as_table_like_mut().expect("table-like");
            let gone: Vec<String> = t.iter().map(|(k, _)| k.to_string()).filter(|k| !m.contains_key(k)).collect();
            for k in gone {
                t.remove(&k);
            }
            for (k, v) in m {
                match t.get_mut(k) {
                    Some(old) => update(old, v, inner),
                    None => {
                        t.insert(k, json_to_item(v, inner));
                    }
                }
            }
        }
        Value::Array(new) if item.is_array_of_tables() && !new.is_empty() && new.iter().all(|v| v.is_object() && datetime_text(v).is_none()) => {
            let old = item.as_array_of_tables().expect("an array of tables");
            let mut pool: Vec<Option<&toml_edit::Table>> = old.iter().map(Some).collect();
            let mut out = toml_edit::ArrayOfTables::new();
            for v in new {
                let reused = pool.iter_mut().find(|t| t.is_some_and(|t| table_to_json(t) == *v)).and_then(Option::take);
                match reused {
                    Some(t) => out.push(t.clone()),
                    None => {
                        if let toml_edit::Item::Table(t) = json_to_item(v, false) {
                            out.push(t);
                        }
                    }
                }
            }
            *item = toml_edit::Item::ArrayOfTables(out);
        }
        Value::Array(_) if item.is_array() => {
            if let Some(merged) = merge_array(item, value) {
                *item = merged;
            }
        }
        _ => {
            let mut next = json_to_item(value, inline);
            // An inline comment belongs to the setting even when the
            // user chooses a different value in the settings screens.
            if let (Some(old), Some(new)) = (item.as_value(), next.as_value_mut()) {
                *new.decor_mut() = old.decor().clone();
            }
            *item = next;
        }
    }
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
    out.decor_mut().clone_from(old.decor());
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

/// The lines of `text` that hold the key at `segs` and its value, where
/// comment lines stand above the key.
fn toml_key_lines(text: &str, segs: &[String]) -> Option<std::ops::Range<usize>> {
    let doc = toml_edit::ImDocument::parse(text).ok()?;
    let (last, parents) = segs.split_last()?;
    let mut table = doc.as_table();
    let mut parents = parents.iter();
    while let Some(seg) = parents.next() {
        table = match table.get(seg)? {
            toml_edit::Item::Table(t) => t,
            toml_edit::Item::ArrayOfTables(a) => a.get(parents.next()?.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    let (key, item) = table.get_key_value(last)?;
    if !text[key.leaf_decor().prefix()?.span()?].contains('#') {
        return None;
    }
    let start = text[..key.span()?.start].rfind('\n').map_or(0, |i| i + 1);
    let end = item.as_value()?.span()?.end;
    Some(start..text[end..].find('\n').map_or(text.len(), |i| end + i + 1))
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
        toml_edit::Value::Datetime(d) => {
            let mut m = Map::new();
            m.insert(DATETIME.to_string(), Value::String(d.value().to_string()));
            Value::Object(m)
        }
        toml_edit::Value::Array(a) => Value::Array(a.iter().map(value_to_json).collect()),
        toml_edit::Value::InlineTable(t) => table_to_json(t),
    }
}

/// The text of a datetime as the view holds it.
fn datetime_text(value: &Value) -> Option<&str> {
    match value {
        Value::Object(m) if m.len() == 1 => m.get(DATETIME)?.as_str(),
        _ => None,
    }
}

/// `value` as a TOML item: an object as a table (an inline table under an
/// inline table), an array whose elements are all objects as an array of
/// tables, anything else as a value. TOML has no null; a null becomes an
/// empty string.
fn json_to_item(value: &Value, inline: bool) -> toml_edit::Item {
    match value {
        Value::Object(_) if datetime_text(value).is_some() => toml_edit::Item::Value(json_to_value(value)),
        Value::Object(m) if !inline => {
            let mut t = toml_edit::Table::new();
            for (k, v) in m {
                t.insert(k, json_to_item(v, false));
            }
            // A table that holds only tables prints no header of its own,
            // so none stays behind when what it holds is removed.
            if !t.is_empty() && t.iter().all(|(_, i)| i.is_table() || i.is_array_of_tables()) {
                t.set_implicit(true);
            }
            toml_edit::Item::Table(t)
        }
        Value::Array(a) if !inline && !a.is_empty() && a.iter().all(|v| v.is_object() && datetime_text(v).is_none()) => {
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
    if let Some(d) = datetime_text(value).and_then(|t| t.parse::<toml_edit::Datetime>().ok()) {
        return toml_edit::Value::from(d);
    }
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
    fn a_key_removed_on_its_own_leaves_the_comments_above_it() {
        for (name, ptr, before, after) in [
            ("a file header above the only root key", "/k", "# header\n\n# note\nk = 1 # gone\n\n[t]\na = 1\n", "# header\n\n# note\n\n[t]\na = 1\n"),
            ("a block above a key in the middle", "/k", "a = 1\n\n# one\n# two\nk = 2\n# next\nb = 3\n", "a = 1\n\n# one\n# two\n# next\nb = 3\n"),
            ("nothing follows", "/k", "# header\nk = 1", "# header\n"),
            ("only comments follow", "/t/k", "[t]\n# note\nk = 1\n# tail\n", "[t]\n# note\n# tail\n"),
            ("the last key before another table", "/t/k", "[t]\na = 1\n  # note\n  k = [1, # x\n  2]\n[u]\nb = 1\n", "[t]\na = 1\n  # note\n[u]\nb = 1\n"),
            ("an emptied table keeps its header", "/t/k", "[t]\n# note\nk = 1\n\n# u's\n[u]\nb = 1\n", "[t]\n# note\n\n# u's\n[u]\nb = 1\n"),
            ("tables out of order", "/t/k", "[t.s]\na = 1\n[u]\nb = 1\n[t]\n# note\nk = 1\n[v]\nc = 1\n", "[t.s]\na = 1\n[u]\nb = 1\n[t]\n# note\n[v]\nc = 1\n"),
            ("a dotted key, with the table it alone made", "/t/s/k", "# note\nt.s.k = 1\na = 1\n", "# note\na = 1\n"),
            ("an element of an array of tables", "/h/1/k", "[[h]]\nk = 1\n[[h]]\n# note\nk = 2\n[[h]]\nk = 3\n", "[[h]]\nk = 1\n[[h]]\n# note\n[[h]]\nk = 3\n"),
        ] {
            let mut d = toml(before);
            d.remove_keeping_comments(ptr);
            assert_eq!(d.render(), after, "{name}");
            assert_eq!(toml(after).view(), d.view(), "{name}");
        }
    }

    #[test]
    fn a_key_with_no_comments_above_it_is_removed_as_remove_does() {
        for (ptr, text) in [
            ("/k", "a = 1\n\nk = 2\n\nb = 3\n"),
            ("/k", "\n\nk = 2\n[t]\n"),
            ("/t/k", "# t's\nt = { k = 1, a = 2 } # here\n"),
            ("/t", "a = 1\n# t's\n[t]\nk = 1\n"),
            ("/none/k", "# header\na = 1\n"),
            ("/a/0", "# header\na = [1, 2]\n"),
        ] {
            let (mut own, mut plain) = (toml(text), toml(text));
            own.remove_keeping_comments(ptr);
            plain.remove(ptr);
            assert_eq!(own.render(), plain.render(), "{ptr} in {text}");
        }
        let mut d = Doc::parse(Format::Json, "{\"a\": {\"k\": 1, \"b\": 2}}", Path::new("s.json")).unwrap();
        d.remove_keeping_comments("/a/k");
        assert_eq!(d.view(), json!({"a": {"b": 2}}));
    }

    #[test]
    fn a_toml_view_reads_tables_arrays_and_scalars() {
        let d = toml("a = 1\n[[h.Stop]]\ncommand = \"x\"\n[t]\nf = 1.5\nb = true\n");
        assert_eq!(d.view(), json!({"a": 1, "h": {"Stop": [{"command": "x"}]}, "t": {"f": 1.5, "b": true}}));
        assert_eq!(d.get("/h/Stop/0/command"), Some(json!("x")));
    }

    #[test]
    fn a_toml_datetime_has_a_type_of_its_own_in_the_view() {
        let text = "[t]\nwhen = 1979-05-27T07:32:00Z # dated\n";
        let mut d = toml(text);
        let dated = json!({"when": {DATETIME: "1979-05-27T07:32:00Z"}});
        assert_eq!(d.get("/t"), Some(dated.clone()));
        assert_ne!(d.get("/t"), Some(json!({"when": "1979-05-27T07:32:00Z"})), "a datetime turned string is a change the audit sees");
        d.set("/t", dated);
        assert_eq!(d.render(), text, "an equal value is not rewritten");
        d.set("/t/also", json!({DATETIME: "2001-01-01"}));
        assert!(d.render().contains("also = 2001-01-01\n"), "{}", d.render());
    }

    #[test]
    fn a_toml_table_is_merged_in_place_with_each_element_kept() {
        let text = "[[h.Stop]]\n# the user's\nc = \"mine\" # here\n\n[[h.Stop]]\nc = \"ours\"\n";
        let mut d = toml(text);
        d.set("/h", json!({"Stop": [{"c": "mine"}]}));
        assert_eq!(d.render(), "[[h.Stop]]\n# the user's\nc = \"mine\" # here\n");
        d.set("/h", json!({"Stop": [{"c": "mine"}, {"c": "new"}]}));
        assert!(d.render().starts_with("[[h.Stop]]\n# the user's\nc = \"mine\" # here\n"), "{}", d.render());
        d.set("/h", json!({}));
        assert_eq!(d.render(), "", "an implicit table left empty prints nothing");
    }

    #[test]
    fn a_created_table_of_tables_prints_no_header_of_its_own() {
        let mut d = toml("model = \"x\"\n");
        d.set("/hooks", json!({"Stop": [{"c": "ours"}]}));
        let text = d.render();
        assert!(!text.contains("[hooks]"), "{text}");
        assert!(text.contains("[[hooks.Stop]]\nc = \"ours\"\n"), "{text}");
        // The user adds an entry; withdrawing ours leaves no header behind.
        let mut d = toml(&format!("{text}\n[[hooks.Stop]]\nc = \"mine\"\n"));
        d.set("/hooks", json!({"Stop": [{"c": "mine"}]}));
        let text = d.render();
        assert!(!text.contains("[hooks]"), "{text}");
        assert_eq!(d.view(), json!({"model": "x", "hooks": {"Stop": [{"c": "mine"}]}}));
        // A table holding a value keeps its header.
        let mut d = toml("");
        d.set("/t", json!({"k": 1, "s": {"j": 2}}));
        assert!(d.render().starts_with("[t]\nk = 1\n"), "{}", d.render());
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
