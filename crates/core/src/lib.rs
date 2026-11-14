//! Core library of agent-customize-manager (acm).
//!
//! P1 only provides path resolution and CLI shim resolution. Harness adapters,
//! the asset model and safe writes arrive in later phases.

pub mod cli;
pub mod paths;
