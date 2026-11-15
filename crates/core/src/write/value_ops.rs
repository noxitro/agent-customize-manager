//! A JSON / JSONC file being edited: the text edits of [`super::jsonc_edit`]
//! and the same edits on the parsed value, side by side.
//!
//! After all edits, [`JsonWork::check`] parses the new text and compares it
//! with the value, key order included. A text edit that touched anything else
//! (or broke the syntax) fails the plan before anything is written.

use serde_json::{Map, Value};

use super::jsonc_edit::{Doc, EditError, Removed, Seg, path_label};
use crate::scan::jsonc;

/// `true` when `a` and `b` are equal and every object has its keys in the
/// same order (`serde_json`'s `==` ignores the order).
pub fn ordered_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .zip(y.iter())
                    .all(|((ka, va), (kb, vb))| ka == kb && ordered_eq(va, vb))
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| ordered_eq(p, q))
        }
        _ => a == b,
    }
}

fn get<'v>(v: &'v Value, path: &[Seg]) -> Option<&'v Value> {
    let mut cur = v;
    for seg in path {
        cur = match seg {
            Seg::Key(k) => cur.as_object()?.get(k)?,
            Seg::Index(i) => cur.as_array()?.get(*i)?,
        };
    }
    Some(cur)
}

fn get_mut<'v>(v: &'v mut Value, path: &[Seg]) -> Result<&'v mut Value, EditError> {
    let mut cur = v;
    for (i, seg) in path.iter().enumerate() {
        let here = || path_label(&path[..=i]);
        cur = match seg {
            Seg::Key(k) => cur
                .as_object_mut()
                .ok_or_else(|| EditError::NotObject(path_label(&path[..i])))?
                .get_mut(k)
                .ok_or_else(|| EditError::NotFound(here()))?,
            Seg::Index(ix) => cur
                .as_array_mut()
                .ok_or_else(|| EditError::NotArray(path_label(&path[..i])))?
                .get_mut(*ix)
                .ok_or_else(|| EditError::NotFound(here()))?,
        };
    }
    Ok(cur)
}

fn obj_mut<'v>(v: &'v mut Value, path: &[Seg]) -> Result<&'v mut Map<String, Value>, EditError> {
    get_mut(v, path)?
        .as_object_mut()
        .ok_or_else(|| EditError::NotObject(path_label(path)))
}

fn arr_mut<'v>(v: &'v mut Value, path: &[Seg]) -> Result<&'v mut Vec<Value>, EditError> {
    get_mut(v, path)?
        .as_array_mut()
        .ok_or_else(|| EditError::NotArray(path_label(path)))
}

/// A JSON / JSONC document with its expected value.
#[derive(Debug, Clone)]
pub struct JsonWork {
    doc: Doc,
    value: Value,
}

impl JsonWork {
    pub fn parse(text: &str) -> Result<Self, EditError> {
        let doc = Doc::parse(text)?;
        let value = jsonc::parse(text).map_err(|_| EditError::Parse)?;
        Ok(Self { doc, value })
    }

    pub fn text(&self) -> &str {
        self.doc.text()
    }

    pub fn value(&self) -> &Value {
        &self.value
    }

    pub fn get(&self, path: &[Seg]) -> Option<&Value> {
        get(&self.value, path)
    }

    pub fn set(&mut self, path: &[Seg], key: &str, v: Value) -> Result<(), EditError> {
        self.doc.set(path, key, &v)?;
        let obj = obj_mut(&mut self.value, path)?;
        // `insert` keeps the position of an existing key and appends a new one,
        // like the text edit.
        obj.insert(key.to_string(), v);
        Ok(())
    }

    pub fn remove(&mut self, path: &[Seg], key: &str) -> Result<Option<Removed>, EditError> {
        let r = self.doc.remove(path, key)?;
        if r.is_some() {
            obj_mut(&mut self.value, path)?.shift_remove(key);
        }
        Ok(r)
    }

    /// Puts back a member removed earlier; `value` is its parsed value.
    pub fn restore(
        &mut self,
        path: &[Seg],
        key: &str,
        removed: &Removed,
        value: Value,
    ) -> Result<(), EditError> {
        self.doc.restore(path, key, removed)?;
        // Mirror the place the text edit chose.
        let keys: Vec<String> = self
            .doc
            .value_at(path)?
            .as_object()
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();
        let at = keys.iter().position(|k| k == key).unwrap_or(keys.len());
        let obj = obj_mut(&mut self.value, path)?;
        obj.shift_insert(at.min(obj.len()), key.to_string(), value);
        Ok(())
    }

    pub fn ensure_object(&mut self, path: &[Seg]) -> Result<(), EditError> {
        self.doc.ensure_object(path)?;
        for i in 0..path.len() {
            let Seg::Key(k) = &path[i] else {
                return Err(EditError::NotObject(path_label(&path[..=i])));
            };
            let parent = obj_mut(&mut self.value, &path[..i])?;
            if !parent.contains_key(k) {
                parent.insert(k.clone(), Value::Object(Map::new()));
            }
        }
        Ok(())
    }

    pub fn ensure_array(&mut self, path: &[Seg], key: &str) -> Result<(), EditError> {
        self.ensure_object(path)?;
        self.doc.ensure_array(path, key)?;
        let obj = obj_mut(&mut self.value, path)?;
        if !obj.contains_key(key) {
            obj.insert(key.to_string(), Value::Array(Vec::new()));
        }
        Ok(())
    }

    pub fn push(&mut self, path: &[Seg], v: Value) -> Result<(), EditError> {
        self.doc.push(path, &v)?;
        arr_mut(&mut self.value, path)?.push(v);
        Ok(())
    }

    pub fn remove_index(&mut self, path: &[Seg], ix: usize) -> Result<(), EditError> {
        self.doc.remove_index(path, ix)?;
        arr_mut(&mut self.value, path)?.remove(ix);
        Ok(())
    }

    /// Removes the containers along `path` that became empty.
    pub fn prune_empty(&mut self, path: &[Seg]) -> Result<(), EditError> {
        self.doc.prune_empty(path)?;
        for depth in (1..=path.len()).rev() {
            let here = &path[..depth];
            match get(&self.value, here) {
                None => continue,
                Some(Value::Object(m)) if m.is_empty() => {}
                Some(Value::Array(a)) if a.is_empty() => {}
                Some(_) => break,
            }
            match &here[depth - 1] {
                Seg::Key(k) => {
                    obj_mut(&mut self.value, &here[..depth - 1])?.shift_remove(k);
                }
                Seg::Index(i) => {
                    arr_mut(&mut self.value, &here[..depth - 1])?.remove(*i);
                }
            }
        }
        Ok(())
    }

    /// The text parses to exactly the expected value (order included), and
    /// a file that was strict JSON stays strict JSON.
    pub fn check(&self, strict: bool) -> Result<(), EditError> {
        let text = self.text().trim_start_matches('\u{feff}');
        let parsed = if strict {
            serde_json::from_str::<Value>(text).map_err(|_| EditError::Parse)?
        } else {
            jsonc::parse(text).map_err(|_| EditError::Parse)?
        };
        if ordered_eq(&parsed, &self.value) {
            Ok(())
        } else {
            Err(EditError::Parse)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn mirror_matches_text() {
        let src = "{\n  // c\n  \"b\": 1,\n  \"a\": {\"x\": [1]},\n}\n";
        let mut w = JsonWork::parse(src).unwrap();
        w.ensure_array(&[Seg::key("p"), Seg::key("q")], "list")
            .unwrap();
        w.push(
            &[Seg::key("p"), Seg::key("q"), Seg::key("list")],
            json!("v"),
        )
        .unwrap();
        w.set(&[], "b", json!(2)).unwrap();
        let r = w.remove(&[], "a").unwrap().unwrap();
        w.check(false).unwrap();
        w.restore(&[], "a", &r, json!({"x": [1]})).unwrap();
        w.check(false).unwrap();
        let keys: Vec<&String> = w.value().as_object().unwrap().keys().collect();
        assert_eq!(keys, ["b", "a", "p"]);
        // Not strict JSON (comment, trailing comma).
        assert!(w.check(true).is_err());
    }

    #[test]
    fn ordered_eq_sees_key_order() {
        let a: Value = serde_json::from_str(r#"{"a":1,"b":2}"#).unwrap();
        let b: Value = serde_json::from_str(r#"{"b":2,"a":1}"#).unwrap();
        assert_eq!(a, b);
        assert!(!ordered_eq(&a, &b));
    }
}
