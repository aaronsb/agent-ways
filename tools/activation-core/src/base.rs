// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The base: what the driver last applied in one target, the record a
//! three-way merge and a withdrawal read.
//!
//! A target's base lives in a folder its caller names, which is
//! `$XDG_STATE_HOME/agent-ways/targets/<key>/`. The folder holds the
//! target's record (`target.json`: the app roots its templates were
//! rendered for, the links its last apply wanted, the extensions it
//! installed), one file per document a spec touches (the slices of that
//! document agent-ways wrote), and each rendered extension bundle. A caller
//! may keep one document's base at a file of its own choosing, as a target
//! set up before this store keeps its base at an older path.
//!
//! References:
//! - ADR-520 item 3: where a target's base lives, and a file per document.

use crate::Error;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Where one target's base lives.
#[derive(Clone, Debug)]
pub struct BaseStore {
    dir: PathBuf,
    files: BTreeMap<String, PathBuf>,
}

/// The target's own record.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TargetRecord {
    /// The app roots the target's templates were last rendered for.
    #[serde(default)]
    pub roots: Vec<String>,
    /// Each link path the last apply wanted, with the folder it points at.
    #[serde(default)]
    pub links: BTreeMap<String, String>,
    /// Each extension the driver installed, by id.
    #[serde(default)]
    pub extensions: BTreeMap<String, ExtensionRecord>,
    /// Each named entry registered through a harness's command line, by
    /// name, with the value registered.
    #[serde(default)]
    pub named: BTreeMap<String, Value>,
}

/// What the driver did with one extension.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionRecord {
    /// The marketplace folder it added.
    #[serde(default)]
    pub marketplace_dir: Option<String>,
    /// Whether it installed the extension and has not removed it since.
    #[serde(default)]
    pub installed: bool,
    /// The version it installed.
    #[serde(default)]
    pub version: Option<String>,
}

/// The slices of one document agent-ways wrote, by pointer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DocBase {
    /// Hook entries per table pointer, per event.
    #[serde(default)]
    pub hooks: BTreeMap<String, Map<String, Value>>,
    /// Strings added to the list at each pointer.
    #[serde(default)]
    pub strings: BTreeMap<String, Vec<String>>,
    /// Each scalar written, with the value it replaced.
    #[serde(default)]
    pub scalars: BTreeMap<String, ScalarBase>,
    /// Each named entry written, by its full pointer.
    #[serde(default)]
    pub named: BTreeMap<String, Value>,
}

/// A scalar the driver owns: the value it wrote and the one it replaced.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScalarBase {
    pub value: Value,
    #[serde(default)]
    pub prior: Option<Value>,
}

impl DocBase {
    pub fn is_empty(&self) -> bool {
        self.hooks.values().all(Map::is_empty) && self.strings.values().all(Vec::is_empty) && self.scalars.is_empty() && self.named.is_empty()
    }
}

impl BaseStore {
    /// The base kept in `dir`.
    pub fn new(dir: impl Into<PathBuf>) -> BaseStore {
        BaseStore { dir: dir.into(), files: BTreeMap::new() }
    }

    /// Keep the base of the document at `document` in `file`.
    pub fn with_document_file(mut self, document: &str, file: impl Into<PathBuf>) -> BaseStore {
        self.files.insert(document.to_string(), file.into());
        self
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn record_path(&self) -> PathBuf {
        self.dir.join("target.json")
    }

    /// The file holding the base of the document at `document`.
    pub fn document_file(&self, document: &str) -> PathBuf {
        self.files.get(document).cloned().unwrap_or_else(|| self.dir.join("documents").join(format!("{}.json", file_key(document))))
    }

    /// The folder a rendered marketplace is written to.
    pub fn bundle_dir(&self, marketplace: &str) -> PathBuf {
        self.dir.join("extensions").join(file_key(marketplace))
    }

    /// The target's record; `None` before the first apply.
    pub fn read_record(&self) -> Result<Option<TargetRecord>, Error> {
        read_json(&self.record_path())
    }

    pub fn write_record(&self, record: &TargetRecord) -> Result<(), Error> {
        write_json(&self.record_path(), record)
    }

    /// The base of one document; `None` when none is on disk.
    pub fn read_document(&self, document: &str) -> Result<Option<DocBase>, Error> {
        read_json(&self.document_file(document))
    }

    pub fn write_document(&self, document: &str, base: &DocBase) -> Result<(), Error> {
        write_json(&self.document_file(document), base)
    }
}

/// A file name for `s`: letters, digits, `.` and `_` kept, the rest `-`.
fn file_key(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_') { c } else { '-' }).collect()
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<Option<T>, Error> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).map(Some).map_err(|e| Error(format!("reading the base {}: {e}", path.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Error(format!("reading the base {}: {e}", path.display()))),
    }
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), Error> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| Error(format!("creating {}: {e}", parent.display())))?;
    }
    let mut body = serde_json::to_string_pretty(value).map_err(|e| Error(e.to_string()))?;
    body.push('\n');
    agent_settings::writer::write_atomic(path, body).map_err(|e| Error(format!("writing the base {}: {e}", path.display())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_document_base_has_a_file_of_its_own_unless_the_caller_names_one() {
        let store = BaseStore::new("/state/t");
        assert_eq!(store.document_file("/h/.x/conf.toml"), PathBuf::from("/state/t/documents/-h-.x-conf.toml.json"));
        let store = store.with_document_file("/h/p.json", "/state/applied.json");
        assert_eq!(store.document_file("/h/p.json"), PathBuf::from("/state/applied.json"));
        assert!(DocBase::default().is_empty());
    }
}
