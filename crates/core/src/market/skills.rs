//! Skill repositories on GitHub.
//!
//! The list costs one API call per repository: the recursive git tree of the
//! default branch (`GET /repos/{owner}/{repo}/git/trees/HEAD?recursive=1`),
//! conditional with its ETag and reused for 24 hours. The unauthenticated API
//! allows 60 calls an hour per address (measured: a 304 counts too). Every
//! `SKILL.md` found is a listing; when the repository has a `skills/` folder,
//! only the skills under it are listed (a template at the root is not a skill).
//!
//! The description of a skill comes from its `SKILL.md`, which is fetched from
//! `raw.githubusercontent.com` (not the API) only when its detail is opened.
//! Once fetched, the list shows the cached description too.

use serde_json::Value;

use super::model::{Link, LinkKind, MarketDetail, MarketItem, MarketKind, SourceId};
use super::net::Fetch;
use super::text::{self, MAX_DESCRIPTION, MAX_NAME, MAX_TEXT_BYTES};
use super::{Acc, Ctx, about, item_id};
use crate::scan::frontmatter::{self, Parsed};
use crate::text::Text;

/// Repositories listed by default.
pub const DEFAULT_REPOS: [&str; 2] = ["anthropics/skills", "vercel-labs/agent-skills"];

const SRC: SourceId = SourceId::SkillRepos;
/// Upper bound of listings per repository.
const MAX_SKILLS_PER_REPO: usize = 500;

/// The file list of the default branch. The update checks of the
/// lock-file skills ask the same URL (and so share its cache and ETag).
fn tree_url(repo: &str) -> String {
    crate::update::lock::tree_url(&crate::update::GithubBase::production(), repo, "HEAD")
}

/// `https://raw.githubusercontent.com/<repo>/HEAD/<path>`, each path segment
/// percent-encoded.
fn raw_url(repo: &str, path: &str) -> Option<String> {
    let mut u = url::Url::parse(&format!("https://raw.githubusercontent.com/{repo}/HEAD/")).ok()?;
    u.path_segments_mut()
        .ok()?
        .pop_if_empty()
        .extend(path.split('/'));
    Some(u.to_string())
}

fn safe_path(p: &str) -> bool {
    !p.is_empty()
        && p.len() <= 400
        && !p.starts_with('/')
        && p.split('/').all(|s| !s.is_empty() && s != "." && s != "..")
        && !p.chars().any(|c| c.is_control())
}

/// An answer GitHub did not give in the shape acm knows.
fn shape() -> Text {
    crate::text!(
        "応答の形式が想定と違います",
        "The response is not in a form acm knows"
    )
}

/// `SKILL.md` paths of a git tree answer, or why it is not understood.
pub fn skill_paths(body: &str) -> Result<(Vec<String>, bool), Text> {
    let v: Value = serde_json::from_str(body).map_err(|_| shape())?;
    let tree = v.get("tree").and_then(Value::as_array).ok_or_else(shape)?;
    let truncated = v.get("truncated").and_then(Value::as_bool).unwrap_or(false);
    let mut all: Vec<String> = tree
        .iter()
        .filter(|e| e.get("type").and_then(Value::as_str) == Some("blob"))
        .filter_map(|e| e.get("path").and_then(Value::as_str))
        .filter(|p| p.ends_with("/SKILL.md") && safe_path(p))
        .map(str::to_string)
        .collect();
    if all.iter().any(|p| p.starts_with("skills/")) {
        all.retain(|p| p.starts_with("skills/"));
    }
    all.sort();
    all.truncate(MAX_SKILLS_PER_REPO);
    Ok((all, truncated))
}

/// Description from a cached SKILL.md, if any.
fn cached_description<F: Fetch>(ctx: &Ctx<'_, F>, url: &str) -> Option<String> {
    let e = ctx.cache.load(SRC.slug(), url)?;
    description_of(&e.body)
}

fn description_of(body: &str) -> Option<String> {
    let fm = match frontmatter::parse(body) {
        Parsed::Ok(f) | Parsed::Invalid(f) => f,
        Parsed::Missing => return None,
    };
    text::opt_line(fm.description.as_deref(), MAX_DESCRIPTION)
}

pub(super) async fn load<F: Fetch>(ctx: &Ctx<'_, F>) -> Acc {
    let mut acc = Acc::new(SRC);
    for repo in DEFAULT_REPOS {
        let c = match ctx.fetch(SRC, &tree_url(repo)).await {
            Ok(c) => c,
            Err(e) => {
                acc.fail(about(repo, &e));
                continue;
            }
        };
        let (paths, truncated) = match skill_paths(&c.body) {
            Ok(x) => x,
            Err(m) => {
                acc.fail(about(repo, &m));
                continue;
            }
        };
        acc.cached(repo, &c);
        if truncated {
            acc.note(crate::text!(
                "{repo}: ファイルが多いため、GitHub が一覧の一部だけを返しました",
                "{repo}: The repository has so many files that GitHub returned only part of the list",
                repo = repo,
            ));
        }
        for path in paths {
            let dir = path.trim_end_matches("/SKILL.md");
            let name = text::line(dir.rsplit('/').next().unwrap_or(dir), MAX_NAME);
            let detail_url = raw_url(repo, &path);
            let description = detail_url
                .as_deref()
                .and_then(|u| cached_description(ctx, u))
                .unwrap_or_default();
            let links = text::https_url(&format!("https://github.com/{repo}/tree/HEAD/{dir}"))
                .map(|url| {
                    vec![Link {
                        kind: LinkKind::Source,
                        url,
                    }]
                })
                .unwrap_or_default();
            acc.items.push(MarketItem {
                id: item_id(SRC, repo, &path),
                source: SRC,
                kind: MarketKind::Skill,
                installed: ctx.index.skill(repo, &path, &name),
                title: None,
                description,
                version: None,
                catalog: repo.to_string(),
                marketplace_id: None,
                links,
                category: None,
                author: None,
                updated_at: None,
                installs: None,
                mcp: None,
                deprecated: false,
                has_detail: detail_url.is_some(),
                path: Some(text::line(&path, 400)),
                detail_url,
                name,
            });
        }
    }
    acc
}

/// Fills a detail from a SKILL.md body: frontmatter description and the
/// whole file as plain text.
pub(super) fn fill_detail(d: &mut MarketDetail, body: &str) {
    if let Some(desc) = description_of(body) {
        d.description = desc;
    }
    let (t, cut) = text::block(body, MAX_TEXT_BYTES);
    d.file = Some("SKILL.md".to_string());
    d.text = Some(t);
    d.truncated = cut;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_prefer_the_skills_folder() {
        let body = r#"{"truncated":false,"tree":[
            {"path":"skills/pdf/SKILL.md","type":"blob"},
            {"path":"template/SKILL.md","type":"blob"},
            {"path":"skills/x","type":"tree"},
            {"path":"skills/../evil/SKILL.md","type":"blob"},
            {"path":"skills/a/SKILL.md","type":"blob"}]}"#;
        let (p, t) = skill_paths(body).unwrap();
        assert_eq!(p, vec!["skills/a/SKILL.md", "skills/pdf/SKILL.md"]);
        assert!(!t);
        let (p, _) = skill_paths(r#"{"tree":[{"path":"one/SKILL.md","type":"blob"}]}"#).unwrap();
        assert_eq!(p, vec!["one/SKILL.md"]);
        assert!(skill_paths("{}").is_err());
        assert!(skill_paths("<html>").is_err());
    }

    /// The listing and the update checks ask GitHub the same URL.
    #[test]
    fn the_tree_url_is_the_one_the_updates_ask() {
        assert_eq!(
            tree_url("anthropics/skills"),
            "https://api.github.com/repos/anthropics/skills/git/trees/HEAD?recursive=1"
        );
    }

    #[test]
    fn raw_urls_are_encoded() {
        assert_eq!(
            raw_url("o/r", "skills/a b/SKILL.md").as_deref(),
            Some("https://raw.githubusercontent.com/o/r/HEAD/skills/a%20b/SKILL.md")
        );
    }
}
