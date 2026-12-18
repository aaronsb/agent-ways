// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! JSON pointers (RFC 6901) over a document's view.

use serde_json::{Map, Value};

/// The segments of `pointer`: `""` is the whole document, `/a/b` names `b`
/// under `a`, with `~1` for `/` and `~0` for `~` inside a segment.
pub fn segments(pointer: &str) -> Vec<String> {
    if pointer.is_empty() {
        return Vec::new();
    }
    pointer.trim_start_matches('/').split('/').map(|s| s.replace("~1", "/").replace("~0", "~")).collect()
}

/// `pointer` with `name` appended as one more segment.
pub fn child(pointer: &str, name: &str) -> String {
    format!("{pointer}/{}", name.replace('~', "~0").replace('/', "~1"))
}

/// Whether one pointer is the other or lies under it.
pub fn overlaps(a: &str, b: &str) -> bool {
    let (a, b) = (segments(a), segments(b));
    let n = a.len().min(b.len());
    a[..n] == b[..n]
}

/// The value at `pointer` in `v`.
pub fn get<'a>(v: &'a Value, pointer: &str) -> Option<&'a Value> {
    let mut cur = v;
    for seg in segments(pointer) {
        cur = match cur {
            Value::Object(m) => m.get(&seg)?,
            Value::Array(a) => a.get(seg.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(cur)
}

/// Set the value at `pointer`, creating the objects above it. A segment
/// that runs into a value that is not an object is replaced by an object.
pub fn set(v: &mut Value, pointer: &str, value: Value) {
    let segs = segments(pointer);
    let Some((last, parents)) = segs.split_last() else {
        *v = value;
        return;
    };
    let mut cur = v;
    for seg in parents {
        if !cur.is_object() {
            *cur = Value::Object(Map::new());
        }
        cur = cur.as_object_mut().expect("an object").entry(seg.clone()).or_insert_with(|| Value::Object(Map::new()));
    }
    if !cur.is_object() {
        *cur = Value::Object(Map::new());
    }
    cur.as_object_mut().expect("an object").insert(last.clone(), value);
}

/// Remove the value at `pointer`; nothing when it is absent.
pub fn remove(v: &mut Value, pointer: &str) -> Option<Value> {
    let segs = segments(pointer);
    let (last, parents) = segs.split_last()?;
    let mut cur = v;
    for seg in parents {
        cur = match cur {
            Value::Object(m) => m.get_mut(seg)?,
            Value::Array(a) => a.get_mut(seg.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    match cur {
        Value::Object(m) => m.shift_remove(last),
        Value::Array(a) => {
            let i = last.parse::<usize>().ok().filter(|i| *i < a.len())?;
            Some(a.remove(i))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pointers_read_write_and_remove() {
        let mut v = json!({"a": {"b/c": [1, 2]}, "z": 1});
        assert_eq!(get(&v, "/a/b~1c/1"), Some(&json!(2)));
        assert_eq!(get(&v, ""), Some(&v.clone()));
        set(&mut v, "/x/y", json!(true));
        assert_eq!(v["x"]["y"], json!(true));
        set(&mut v, "/z/w", json!(3));
        assert_eq!(v["z"], json!({"w": 3}), "a scalar in the way becomes an object");
        assert_eq!(remove(&mut v, "/a/b~1c/0"), Some(json!(1)));
        assert_eq!(remove(&mut v, "/nope/x"), None);
        assert_eq!(child("/m", "a/b"), "/m/a~1b");
        assert!(overlaps("/hooks", "/hooks/state") && overlaps("/hooks/state", "/hooks") && !overlaps("/hooks", "/hooksx"));
    }
}
