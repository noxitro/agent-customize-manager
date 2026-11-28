//! Items acm moved aside (`~/.acm/disabled/ledger.json`): listed as
//! switched off, so they can be switched on again.

use super::{Ctx, mcp, util};
use crate::model::{Asset, HarnessId, Kind, McpForm, Origin, Reader, Scope, Source, Via};
use crate::write::ledger::{self, Item};

impl Ctx<'_> {
    /// [`super::scan_overlaid`]: a file that the overlay removes (a restore
    /// that moves an item aside again) is no longer read from its place.
    /// Before the ledger is read, so the moved item is not taken for one
    /// that is back in its place.
    fn drop_overlaid_files(&mut self) {
        if self.overlay.is_empty() {
            return;
        }
        let gone = |p: &std::path::Path| {
            matches!(self.overlay.get(&crate::safefs::normalize(p)), Some(None))
        };
        let mut assets = std::mem::take(&mut self.assets);
        assets.retain_mut(|a| {
            let Origin::Files { seen, .. } = &a.origin else {
                return true;
            };
            let kept: Vec<HarnessId> = a
                .readers
                .iter()
                .map(|r| r.harness)
                .filter(|h| {
                    let mine: Vec<_> = seen.iter().filter(|(sh, _)| sh == h).collect();
                    mine.is_empty() || mine.iter().any(|(_, p)| !gone(p))
                })
                .collect();
            a.readers.retain(|r| kept.contains(&r.harness));
            !a.readers.is_empty()
        });
        self.assets = assets;
    }

    pub(super) fn scan_ledger(&mut self) {
        self.drop_overlaid_files();
        let overlaid = self
            .overlay
            .get(&crate::safefs::normalize(&self.paths.ledger_file()))
            .cloned();
        let loaded = match overlaid {
            Some(Some(bytes)) => serde_json::from_slice::<ledger::Ledger>(&bytes)
                .map(|l| (crate::write::engine::Snap::File(bytes), l))
                .map_err(|_| crate::text::common::ledger_invalid()),
            Some(None) => Ok((
                crate::write::engine::Snap::Absent,
                ledger::Ledger::default(),
            )),
            None => ledger::load(self.paths, &self.fs),
        };
        let (_, book) = match loaded {
            Ok(l) => l,
            Err(msg) => {
                self.global_errors.push(msg);
                return;
            }
        };
        for e in book.entries {
            let before = self.assets.len();
            match &e.item {
                Item::JsonMember { file, value, .. } => {
                    let form = match e.harness {
                        HarnessId::Claude => McpForm::ClaudeUser,
                        _ => McpForm::Copilot,
                    };
                    self.push_mcp_shape(
                        e.harness,
                        form,
                        &e.name,
                        mcp::json_shape(value),
                        e.description.clone(),
                        Scope::User,
                        None,
                        file,
                        Some(false),
                    );
                }
                Item::File { path, .. } => {
                    let stored = e.stored_path(self.paths);
                    let file_label = path.file_name().map(|n| n.to_string_lossy().into_owned());
                    let source = Source::manual();
                    self.assets.push(Asset {
                        id: e.asset_id.clone(),
                        kind: e.kind,
                        name: e.name.clone(),
                        description: e.description.clone(),
                        readers: vec![Reader::new(e.harness, Via::Direct, Some(false))],
                        scope: Scope::User,
                        update: source.update_state(),
                        source,
                        enabled: Some(false),
                        updated_at: stored.as_deref().and_then(util::mtime),
                        checked_at: None,
                        update_info: None,
                        path: Some(self.display.path(path)),
                        shared_real_path: false,
                        project: None,
                        content_file: stored.as_ref().and(file_label),
                        mcp: None,
                        warnings: Vec::new(),
                        stashed: true,
                        content_path: stored,
                        origin: Origin::None,
                        upd: Default::default(),
                    });
                }
            }
            if self.assets.len() == before {
                continue;
            }
            // The same item back in its old place (put there by hand)?
            let clash = self.assets[..before]
                .iter()
                .any(|a| a.id == e.asset_id && a.kind == e.kind);
            let a = self.assets.last_mut().expect("pushed above");
            a.id = if clash {
                a.warnings.push(crate::text!(
                    "同じものが元の場所にもあります。戻すと重なるため、このままでは有効にできません",
                    "The same item is in its old place too. Putting it back would overlap it, so acm cannot enable it as it is"
                ));
                util::asset_id(e.kind.as_str(), &format!("stash:{}", e.id))
            } else {
                e.asset_id.clone()
            };
            a.stashed = true;
            a.enabled = Some(false);
            for r in &mut a.readers {
                r.enabled = Some(false);
            }
            a.origin = Origin::Stashed {
                entry: e.id.clone(),
                clash,
            };
            if e.kind != Kind::Mcp {
                a.mcp = None;
            }
        }
    }
}
