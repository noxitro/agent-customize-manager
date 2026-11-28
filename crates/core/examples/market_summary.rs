//! Loads the marketplace listings like the Browse screen does and prints one
//! line per source (state, count, origin, date, time taken).
//!
//! `cargo run --release -p acm-core --example market_summary [-- --refresh] [--installed] [--en]`
//!
//! `--en` prints the sources' messages in English. It contacts only the
//! allow-listed hosts and writes only `~/.acm/cache`.

use std::time::{Instant, SystemTime};

use acm_core::market::{self, net};
use acm_core::paths::Paths;
use acm_core::scan;
use acm_core::text::Lang;

fn main() {
    let force = std::env::args().any(|a| a == "--refresh");
    let lang = if std::env::args().any(|a| a == "--en") {
        Lang::En
    } else {
        Lang::Ja
    };
    let paths = Paths::resolve().expect("home");
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let fetcher = net::HttpFetcher::new(net::Policy::production()).expect("client");
    let assets = scan::scan(&paths);
    let started = Instant::now();
    let res = rt.block_on(market::load(
        &paths,
        &fetcher,
        &assets,
        SystemTime::now(),
        force,
    ));
    let took = started.elapsed();
    for s in &res.sources {
        println!(
            "{:<20} {:<6} {:>5} 件  origin={:<8} fetchedAt={}  catalogs={:?}{}",
            s.name,
            format!("{:?}", s.state).to_lowercase(),
            s.count,
            s.origin
                .map(|o| format!("{o:?}").to_lowercase())
                .unwrap_or_else(|| "-".into()),
            s.fetched_at.as_deref().unwrap_or("-"),
            s.catalogs,
            s.limited
                .map(|l| format!("  (先頭 {} ページ)", l.pages))
                .unwrap_or_default(),
        );
        for m in &s.messages {
            println!("    - {}", m.pick(lang));
        }
    }
    let installed = res
        .items
        .iter()
        .filter(|i| i.installed == market::model::Installed::Yes)
        .count();
    let same = res
        .items
        .iter()
        .filter(|i| i.installed == market::model::Installed::SameName)
        .count();
    if std::env::args().any(|a| a == "--installed") {
        for i in res
            .items
            .iter()
            .filter(|i| i.installed != market::model::Installed::No)
        {
            println!(
                "  {:?} {:?} {} @ {}",
                i.installed, i.source, i.name, i.catalog
            );
        }
    }
    println!(
        "合計 {} 件(導入済み {installed}、同じ名前あり {same})、{} ms",
        res.items.len(),
        took.as_millis()
    );
}
