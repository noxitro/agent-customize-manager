//! Why no update was checked or planned (P5). The screen gets its
//! [`Describe::problem`]; `Display` is the Japanese message (logs, tests).

use crate::model::UpdateCode;
use crate::text::{self, Describe, Problem, Sep, Text};
use crate::write::engine::WriteError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateError {
    /// The asset is not in the list (any more).
    NotFound,
    /// acm does not check or update it: why, one sentence per line, and
    /// the files concerned (`~` form or paths in the repository).
    Refused {
        code: UpdateCode,
        lines: Vec<Text>,
        paths: Vec<String>,
    },
    /// GitHub's rate limit is used up; acm does not ask it before `until`
    /// (ISO 8601) when that is known. The screen writes the time itself.
    RateLimited { until: Option<String> },
    /// A failure on the side of the writes (a link, a denied file, ...).
    Write(WriteError),
}

impl UpdateError {
    /// Refused for one reason.
    pub fn refused(code: UpdateCode, line: Text) -> Self {
        UpdateError::Refused {
            code,
            lines: vec![line],
            paths: Vec::new(),
        }
    }

    /// acm does not update it, for one reason ([`UpdateCode::NotUpdatable`]).
    pub fn not_updatable(line: Text) -> Self {
        UpdateError::refused(UpdateCode::NotUpdatable, line)
    }

    pub fn code(&self) -> &'static str {
        match self {
            UpdateError::NotFound => "not_found",
            UpdateError::Refused { code, .. } => code.as_str(),
            UpdateError::RateLimited { .. } => UpdateCode::RateLimited.as_str(),
            UpdateError::Write(e) => e.code(),
        }
    }
}

impl From<WriteError> for UpdateError {
    fn from(e: WriteError) -> Self {
        UpdateError::Write(e)
    }
}

impl Describe for UpdateError {
    fn code(&self) -> &'static str {
        UpdateError::code(self)
    }

    fn problem(&self) -> Problem {
        match self {
            UpdateError::NotFound => Problem {
                lines: vec![
                    crate::text!("この資産は見つかりません。", "This asset was not found."),
                    crate::text!("一覧を読み直してください。", "Reload the list."),
                ],
                ..Problem::default()
            },
            UpdateError::Refused { lines, paths, .. } => {
                let mut lines: Vec<Text> = lines.iter().map(Text::as_sentence).collect();
                if !paths.is_empty() {
                    lines.push(crate::text!(
                        "該当するファイル: {paths}。",
                        "The files concerned: {paths}.",
                        paths = text::list(paths, Sep::Comma),
                    ));
                }
                Problem {
                    lines,
                    ..Problem::default()
                }
            }
            UpdateError::RateLimited { .. } => Problem::line(crate::text!(
                "GitHub の回数の上限に達したため、しばらく GitHub には問い合わせません",
                "GitHub’s rate limit is used up, so acm does not ask GitHub for a while"
            )),
            UpdateError::Write(e) => e.problem(),
        }
    }
}

impl std::fmt::Display for UpdateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.problem().message().ja())
    }
}

impl std::error::Error for UpdateError {}
