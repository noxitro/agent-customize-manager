//! Loads the marketplace listings like the Browse screen does and prints one
//! line per source (state, count, origin, date, time taken).
//!
//! `cargo run --release -p acm-core --example market_summary [-- --refresh] [--installed] [--rows] [--en]`
//!
//! `--rows` adds the marketplaces each harness's source lists (the rows of
//! the marketplace list). `--en` prints the sources' messages in English. It
//! contacts only the allow-listed hosts and writes only `~/.acm/cache`.

use std::time::{Instant, SystemTime};

use acm_core::market::model::Marketplace;
use acm_core::market::{self, net};
use acm_core::paths::Paths;
use acm_core::scan;
use acm_core::text::Lang;

fn main() {
    let force = std::env::args().any(|a| a == "--refresh");
    let rows = std::env::args().any(|a| a == "--rows");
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
        if rows {
            for m in &s.markets {
                row(m, lang);
            }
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

/// One marketplace of a harness: its name and what the list says about it.
fn row(m: &Marketplace, lang: Lang) {
    let at = |n: Option<u32>| n.map_or_else(|| "-".to_string(), |n| n.to_string());
    println!(
        "    * {}  layer={:?} state={:?} plugins={} installed={}{}",
        m.name,
        m.layer,
        m.state,
        at(m.plugins),
        m.installed.plugins,
        if m.default { "  default" } else { "" },
    );
    println!(
        "        source={:?} {}  fetchedAt={} basis={:?}",
        m.source.kind,
        m.source.shown,
        m.fetched_at.as_deref().unwrap_or("-"),
        m.fetched_basis,
    );
    match &m.reason {
        _ if m.removable => println!("        removable"),
        Some(why) => println!("        not removable: {}", why.pick(lang)),
        None => println!("        not removable"),
    }
    if let Some(c) = &m.manual {
        println!("        manual: {c}");
    }
    for t in &m.messages {
        println!("        - {}", t.pick(lang));
    }
}
