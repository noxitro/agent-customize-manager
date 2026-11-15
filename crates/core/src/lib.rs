//! Core library of agent-customize-manager (acm).
//!
//! Path table, guarded read-only file access, the asset model and the read-only
//! scan of every harness (P2a: Claude Code, Copilot and the shared skill folder),
//! plus CLI shim resolution and the read-only marketplace browsing (P3).

pub mod cli;
pub mod content;
pub mod market;
pub mod model;
pub mod paths;
pub mod safefs;
pub mod scan;
