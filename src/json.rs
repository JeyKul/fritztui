//! Flatten JSON into indented rows for the page browser / explorer.

use serde_json::Value;

#[derive(Clone, Debug)]
pub enum Seg {
    Key(String),
    Idx(usize),
}

#[derive(Clone, Debug)]
pub struct Row {
    pub depth: usize,
    pub label: String,
    pub value: Option<String>,
    pub path: Vec<Seg>,
}

fn hint(v: &Value) -> Option<String> {
    for k in ["friendly_name", "name", "description", "Name", "msg", "UID"] {
        if let Some(s) = v.get(k).and_then(Value::as_str) {
            if !s.is_empty() {
                return Some(s.to_string());
            }
        }
    }
    None
}

fn scalar(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "null".into(),
        other => other.to_string(),
    }
}

pub fn flatten(v: &Value) -> Vec<Row> {
    let mut out = Vec::new();
    walk(v, 0, &mut Vec::new(), &mut out);
    out
}

fn walk(v: &Value, depth: usize, path: &mut Vec<Seg>, out: &mut Vec<Row>) {
    match v {
        Value::Object(m) => {
            for (k, child) in m {
                path.push(Seg::Key(k.clone()));
                push(k.clone(), child, depth, path, out);
                path.pop();
            }
        }
        Value::Array(a) => {
            for (i, child) in a.iter().enumerate() {
                path.push(Seg::Idx(i));
                let label = match hint(child) {
                    Some(h) => format!("[{i}] {h}"),
                    None => format!("[{i}]"),
                };
                push(label, child, depth, path, out);
                path.pop();
            }
        }
        other => out.push(Row { depth, label: String::new(), value: Some(scalar(other)), path: path.clone() }),
    }
}

fn push(label: String, child: &Value, depth: usize, path: &mut Vec<Seg>, out: &mut Vec<Row>) {
    match child {
        Value::Object(_) | Value::Array(_) => {
            let n = match child {
                Value::Object(m) => m.len(),
                Value::Array(a) => a.len(),
                _ => 0,
            };
            let br = if child.is_array() { format!("[{n}]") } else { format!("{{{n}}}") };
            out.push(Row { depth, label: format!("{label} {br}"), value: None, path: path.clone() });
            walk(child, depth + 1, path, out);
        }
        scalar_v => out.push(Row { depth, label, value: Some(scalar(scalar_v)), path: path.clone() }),
    }
}

/// For the REST explorer: the PUT target for an editable leaf.
///   [key]                → PUT <obj>            {key: v}
///   [list, idx, key]     → PUT <obj>/<list>/UID {key: v}
pub fn rest_target(obj: &str, root: &Value, path: &[Seg]) -> Option<(String, String)> {
    match path {
        [Seg::Key(k)] => Some((obj.to_string(), k.clone())),
        [Seg::Key(list), Seg::Idx(i), Seg::Key(k)] => {
            let uid = root.get(list)?.get(*i)?.get("UID")?.as_str()?;
            Some((format!("{obj}/{list}/{uid}"), k.clone()))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn targets() {
        let v = json!({"a": "1", "rule": [{"UID": "forw1", "x": "2"}]});
        assert_eq!(rest_target("o", &v, &[Seg::Key("a".into())]), Some(("o".into(), "a".into())));
        assert_eq!(
            rest_target("o", &v, &[Seg::Key("rule".into()), Seg::Idx(0), Seg::Key("x".into())]),
            Some(("o/rule/forw1".into(), "x".into()))
        );
        let rows = flatten(&v);
        assert_eq!(rows.len(), 5);
    }
}
