//! Prints a summary of a scan of the current home (or `ACM_HOME`): timing,
//! counts per kind, harness detection and errors, and one line per asset with
//! its readers. MCP details appear only as the masked summary.
//!
//! `cargo run --release -p acm-core --example scan_summary`

use std::collections::BTreeMap;
use std::time::Instant;

use acm_core::paths::Paths;
use acm_core::scan;

fn main() {
    let paths = Paths::resolve().expect("home");
    let mut runs = Vec::new();
    let mut result = None;
    for _ in 0..5 {
        let t = Instant::now();
        let r = scan::scan(&paths);
        runs.push(t.elapsed());
        result = Some(r);
    }
    let r = result.unwrap();
    println!("scan times: {runs:?}");
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for a in &r.assets {
        *counts.entry(a.kind.as_str().to_string()).or_default() += 1;
    }
    println!("counts: {counts:?}");
    for h in &r.harnesses {
        let errors: Vec<&str> = h.errors.iter().map(|e| e.ja()).collect();
        println!(
            "harness {} detected={} errors={errors:?}",
            h.name, h.detected
        );
    }
    for a in &r.assets {
        let warnings: Vec<&str> = a.warnings.iter().map(|w| w.ja()).collect();
        let readers: Vec<String> = a
            .readers
            .iter()
            .map(|x| format!("{}:{:?}", x.harness.as_str(), x.via).to_lowercase())
            .collect();
        println!(
            "{:<8} {:<28} {:<7} enabled={:<11} src={:?}/{} upd={:?} readers=[{}] warn={:?}{}",
            a.kind.as_str(),
            a.name,
            a.scope.as_str(),
            format!("{:?}", a.enabled),
            a.source.kind,
            a.source.label,
            a.update,
            readers.join(","),
            warnings,
            a.mcp
                .as_ref()
                .map(|m| format!(" mcp={}", serde_json::to_string(m).unwrap()))
                .unwrap_or_default()
        );
    }
}
