//! Writing to the harnesses' settings (P4a: switching assets on and off;
//! P5: the updates of [`crate::update`] go through the same plans).
//!
//! Every write is a [`engine::Plan`]: made from the files as they are, shown
//! with its diff ([`display`]), approved by its digest, then applied with a
//! backup ([`engine::apply`]). See `docs/PLAN.md`, "守り".

pub mod display;
pub mod engine;
pub mod jsonc_edit;
pub mod ledger;
pub mod subject;
pub mod toggle;
pub mod value_ops;
