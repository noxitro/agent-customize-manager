//! The input check of a marketplace's source (stage M): the server decides
//! (the screen only looks ahead). A [`SourceSpec`] is made here only, by
//! [`parse`]: every source acm passes to a CLI, records for adding it
//! again ([`super::Readd`]) or binds a plan to went through it.
//!
//! The foundation (unit MF) fixes the shapes; the check itself (owner/repo,
//! `https` URLs without user information, query or fragment, absolute
//! paths on this PC, refs, names and reserved names) is unit MV's. Until
//! then [`parse`] accepts nothing.

use crate::model::{HarnessId, MarketCode};
use crate::paths::Paths;
use crate::safefs::SafeFs;
use crate::text::Text;
use crate::write::engine::WriteError;

use super::super::model::MarketSourceKind;
use super::words;

/// A source that passed the input check. Never translated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceSpec {
    kind: MarketSourceKind,
    /// What the CLI is given: `owner/repo`, the URL, the absolute path.
    arg: String,
    git_ref: Option<String>,
    /// For the person: the URL masked, the path in the `~` form with user
    /// folder names hidden.
    shown: String,
}

impl SourceSpec {
    /// Made by [`parse`] only.
    #[allow(dead_code)] // The skeleton of stage M's unit MF; MV's `parse` makes them.
    fn checked(
        kind: MarketSourceKind,
        arg: String,
        git_ref: Option<String>,
        shown: String,
    ) -> Self {
        SourceSpec {
            kind,
            arg,
            git_ref,
            shown,
        }
    }

    pub fn kind(&self) -> MarketSourceKind {
        self.kind
    }

    pub fn arg(&self) -> &str {
        &self.arg
    }

    pub fn git_ref(&self) -> Option<&str> {
        self.git_ref.as_deref()
    }

    pub fn shown(&self) -> &str {
        &self.shown
    }

    /// The form a plan's approval is bound to: the kind, what the CLI is
    /// given and the ref.
    pub fn canonical(&self) -> String {
        format!(
            "{:?}\0{}\0{}",
            self.kind,
            self.arg,
            self.git_ref.as_deref().unwrap_or("")
        )
    }
}

/// Why a source was refused, with its code (`market_source_invalid`,
/// `market_name_invalid`, `market_reserved`, `market_exists`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceError {
    pub code: MarketCode,
    pub reason: Text,
}

impl From<SourceError> for WriteError {
    fn from(e: SourceError) -> Self {
        WriteError::Refused {
            code: e.code.as_str(),
            reason: e.reason,
            paths: Vec::new(),
        }
    }
}

/// Checks `input` (and `git_ref`) as a source of a marketplace for
/// `harness`. A path is looked at through `fs` (never one on the network).
/// The skeleton accepts nothing.
pub fn parse(
    paths: &Paths,
    fs: &SafeFs,
    harness: HarnessId,
    input: &str,
    git_ref: Option<&str>,
) -> Result<SourceSpec, SourceError> {
    let _ = (paths, fs, harness, input, git_ref);
    Err(SourceError {
        code: MarketCode::SourceInvalid,
        reason: words::not_yet(),
    })
}
