//! `~/.acm/disabled/ledger.json`: what acm moved aside to switch it off, and
//! how to put it back.
//!
//! Only items without a switch of their own are moved: an MCP server entry
//! (Claude Code's user servers, Copilot's servers) is cut out of its file
//! together with its separators; an agent or command file is moved into
//! `~/.acm/disabled/<entry id>/`. A link is not moved: the link alone is
//! removed and its kind and target are recorded, so it can be made again
//! the same way. Its target is never touched.
//!
//! The ledger holds the moved entries as they were, values included, so it
//! stays on this PC and is never sent to the screen as it is.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::engine::{LinkKind, Snap};
use super::jsonc_edit::Removed;
use crate::model::{HarnessId, Kind};
use crate::paths::Paths;
use crate::safefs::{ReadError, SafeFs};

const MAX_LEDGER_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ledger {
    pub version: u32,
    pub entries: Vec<Entry>,
}

impl Default for Ledger {
    fn default() -> Self {
        Self {
            version: 1,
            entries: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    /// The id the asset had in the listing (kept, so it stays selected).
    pub asset_id: String,
    pub kind: Kind,
    pub harness: HarnessId,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub stashed_at: String,
    pub item: Item,
}

/// One moved item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum Item {
    /// A member cut out of a JSON object (`mcpServers.<name>`).
    #[serde(rename_all = "camelCase")]
    JsonMember {
        file: PathBuf,
        object_path: Vec<String>,
        key: String,
        removed: Removed,
        value: Value,
    },
    /// A file moved to `~/.acm/disabled/<id>/<stored>`, or a link removed.
    #[serde(rename_all = "camelCase")]
    File {
        path: PathBuf,
        /// File name of the copy under the entry's folder (real files).
        #[serde(skip_serializing_if = "Option::is_none")]
        stored: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        link_target: Option<PathBuf>,
        #[serde(skip_serializing_if = "Option::is_none")]
        link_kind: Option<LinkKind>,
    },
}

impl Entry {
    /// The copy of a moved file, `~/.acm/disabled/<id>/<stored>`.
    pub fn stored_path(&self, paths: &Paths) -> Option<PathBuf> {
        match &self.item {
            Item::File {
                stored: Some(name), ..
            } if is_plain_name(name) && is_plain_name(&self.id) => {
                Some(paths.disabled_dir().join(&self.id).join(name))
            }
            _ => None,
        }
    }

    /// Where the item was (the config file of a member).
    pub fn original(&self) -> &Path {
        match &self.item {
            Item::JsonMember { file, .. } => file,
            Item::File { path, .. } => path,
        }
    }
}

/// A file or folder name without separators or `..`.
pub fn is_plain_name(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && !s.contains("..")
        && !s.contains(['/', '\\', ':'])
        && !s.chars().any(char::is_control)
}

/// The ledger as it is on disk: its state (for a plan) and its content.
/// Missing → empty. Unreadable or broken → an error (never "empty").
pub fn load(paths: &Paths, fs: &SafeFs) -> Result<(Snap, Ledger), String> {
    let path = paths.ledger_file();
    match fs.read_all(&path, MAX_LEDGER_BYTES) {
        Ok(bytes) => {
            let ledger: Ledger = serde_json::from_slice(&bytes)
                .map_err(|_| "~/.acm/disabled/ledger.json の形式が正しくありません".to_string())?;
            Ok((Snap::File(bytes), ledger))
        }
        Err(ReadError::NotFound) => Ok((Snap::Absent, Ledger::default())),
        Err(_) => Err("~/.acm/disabled/ledger.json を読めませんでした".into()),
    }
}

/// Bytes of `ledger` as written.
pub fn to_bytes(ledger: &Ledger) -> Vec<u8> {
    let mut v = serde_json::to_vec_pretty(ledger).unwrap_or_default();
    v.push(b'\n');
    v
}
