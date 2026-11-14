//! YAML frontmatter of SKILL.md / agent / command files (`name`, `description`).

use yaml_rust2::{Yaml, YamlLoader};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Frontmatter {
    pub name: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Parsed {
    /// Valid YAML mapping.
    Ok(Frontmatter),
    /// The file does not start with a `---` block.
    Missing,
    /// A `---` block exists but is not a valid YAML mapping (or is unterminated).
    /// Holds a best-effort line-based reading.
    Invalid(Frontmatter),
}

/// Splits the frontmatter block off `text`. `None` when there is none;
/// `Some(Err(()))` when it is unterminated.
fn block(text: &str) -> Option<Result<&str, ()>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.split_inclusive('\n');
    let first = lines.next()?;
    if first.trim_end() != "---" {
        return None;
    }
    let start = first.len();
    let mut pos = start;
    for line in lines {
        let t = line.trim_end();
        if t == "---" || t == "..." {
            return Some(Ok(&text[start..pos]));
        }
        pos += line.len();
    }
    Some(Err(()))
}

fn scalar(y: &Yaml) -> Option<String> {
    match y {
        Yaml::String(s) => Some(s.trim().to_string()),
        Yaml::Integer(i) => Some(i.to_string()),
        Yaml::Real(r) => Some(r.clone()),
        Yaml::Boolean(b) => Some(b.to_string()),
        _ => None,
    }
}

/// Line-based fallback: `key: value` at column 0, quotes stripped.
fn lenient(block: &str) -> Frontmatter {
    let get = |key: &str| {
        block.lines().find_map(|l| {
            let rest = l.strip_prefix(key)?.strip_prefix(':')?;
            let v = rest.trim();
            let v = v
                .strip_prefix('"')
                .and_then(|x| x.strip_suffix('"'))
                .or_else(|| v.strip_prefix('\'').and_then(|x| x.strip_suffix('\'')))
                .unwrap_or(v);
            (!v.is_empty() && v != "|" && v != ">").then(|| v.to_string())
        })
    };
    Frontmatter {
        name: get("name"),
        description: get("description"),
    }
}

pub fn parse(text: &str) -> Parsed {
    let block = match block(text) {
        None => return Parsed::Missing,
        Some(Err(())) => return Parsed::Invalid(Frontmatter::default()),
        Some(Ok(b)) => b,
    };
    match YamlLoader::load_from_str(block) {
        Ok(docs) => match docs.first() {
            Some(Yaml::Hash(h)) => {
                let get = |k: &str| h.get(&Yaml::String(k.into())).and_then(scalar);
                Parsed::Ok(Frontmatter {
                    name: get("name").filter(|s| !s.is_empty()),
                    description: get("description"),
                })
            }
            None => Parsed::Ok(Frontmatter::default()),
            Some(_) => Parsed::Invalid(lenient(block)),
        },
        Err(_) => Parsed::Invalid(lenient(block)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_plain_quoted_and_folded() {
        let t = "---\nname: a\ndescription: \"Use when: x\"\nmetadata:\n  v: 1\n---\nbody\n";
        assert_eq!(
            parse(t),
            Parsed::Ok(Frontmatter {
                name: Some("a".into()),
                description: Some("Use when: x".into())
            })
        );
        let t = "---\r\nname: b\r\ndescription: line one\r\n  line two\r\n---\r\n";
        let Parsed::Ok(f) = parse(t) else { panic!() };
        assert_eq!(f.description.as_deref(), Some("line one line two"));
        let t = "\u{feff}---\ndescription: >\n  folded\n  text\n---\n";
        let Parsed::Ok(f) = parse(t) else { panic!() };
        assert_eq!(f.description.as_deref(), Some("folded text"));
        assert_eq!(f.name, None);
    }

    #[test]
    fn missing_and_invalid() {
        assert_eq!(parse("# Title\n"), Parsed::Missing);
        assert_eq!(parse(""), Parsed::Missing);
        assert_eq!(
            parse("---\nname: x\n"),
            Parsed::Invalid(Frontmatter::default())
        );
        // Unquoted ": " inside a plain scalar is a YAML error; fall back.
        let t = "---\nname: x\ndescription: Use when: y\n  bad: [\n---\n";
        let Parsed::Invalid(f) = parse(t) else {
            panic!("{:?}", parse(t))
        };
        assert_eq!(f.name.as_deref(), Some("x"));
        assert_eq!(f.description.as_deref(), Some("Use when: y"));
        // A scalar document is not a mapping.
        assert!(matches!(parse("---\njust text\n---\n"), Parsed::Invalid(_)));
    }
}
