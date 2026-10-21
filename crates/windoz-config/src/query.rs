//! `config --get/--keys/--json/--major-keys/--all-keys`.
//! Ported from AeroSpace (MIT), `Sources/AppBundle/command/impl/ConfigCommand.swift`.

use serde_json::{Map, Value as J};
use windoz_command::expr;
use windoz_command::format::pretty_json;

fn describe(s: &str) -> String {
    expr::describe(s).unwrap_or_else(|_| s.to_string())
}

fn describe_binding(v: &toml::Value) -> Option<String> {
    match v {
        toml::Value::String(s) => Some(describe(s)),
        toml::Value::Array(a) => Some(
            a.iter()
                .filter_map(|e| e.as_str())
                .map(describe)
                .filter(|d| !d.is_empty())
                .collect::<Vec<_>>()
                .join("; "),
        ),
        _ => None,
    }
}

/// `{"mode": {<mode>: {"binding": {<notation>: <commands>}}}}`, like AeroSpace's config map.
fn config_map(src: &str) -> Result<J, String> {
    let table: toml::Table = src
        .parse()
        .map_err(|e: toml::de::Error| e.to_string().trim_end().to_string())?;
    let mut modes = Map::new();
    if let Some(toml::Value::Table(m)) = table.get("mode") {
        for (name, mode) in m {
            let mut bindings = Map::new();
            if let Some(toml::Value::Table(bt)) = mode.get("binding") {
                for (notation, v) in bt {
                    if let Some(d) = describe_binding(v) {
                        bindings.insert(notation.clone(), J::String(d));
                    }
                }
            }
            let mut mode_map = Map::new();
            mode_map.insert("binding".into(), J::Object(bindings));
            modes.insert(name.clone(), J::Object(mode_map));
        }
    }
    let mut root = Map::new();
    root.insert("mode".into(), J::Object(modes));
    Ok(J::Object(root))
}

fn key_path(name: &str) -> Result<Vec<String>, String> {
    if name == "." {
        return Ok(Vec::new());
    }
    if name.is_empty() {
        return Err("Invalid empty key".into());
    }
    if name.contains("..") || name.ends_with('.') {
        return Err(format!("Invalid key '{name}'"));
    }
    Ok(name.split('.').map(str::to_string).collect())
}

fn scalar_text(v: &J) -> Option<String> {
    match v {
        J::String(s) => Some(s.clone()),
        J::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn find<'a>(mut v: &'a J, path: &[String]) -> Result<&'a J, String> {
    for k in path {
        v = match v {
            J::Object(m) => m
                .get(k)
                .ok_or_else(|| format!("No value at key token '{k}'"))?,
            J::Array(a) => {
                let i: usize = k
                    .parse()
                    .map_err(|_| format!("Can't convert key token '{k}' to Int"))?;
                a.get(i)
                    .ok_or_else(|| format!("Index out of bounds. Index: {i}, Size: {}", a.len()))?
            }
            other => {
                return Err(format!(
                    "Can't dereference scalar value '{}'",
                    scalar_text(other).unwrap_or_default()
                ))
            }
        };
    }
    Ok(v)
}

pub(crate) fn query(src: &str, name: &str, json: bool, keys: bool) -> Result<String, String> {
    let path = key_path(name)?;
    let map = config_map(src)?;
    let mut value = find(&map, &path)?.clone();
    if keys {
        value = match value {
            J::Object(m) => {
                let mut ks: Vec<String> = m.keys().cloned().collect();
                ks.sort();
                J::Array(ks.into_iter().map(J::String).collect())
            }
            J::Array(a) => J::Array((0..a.len()).map(|i| J::Number(i.into())).collect()),
            other => {
                return Err(format!(
                    "--keys flag cannot be applied to scalar object '{}'",
                    scalar_text(&other).unwrap_or_default()
                ))
            }
        };
    }
    if json {
        return Ok(pretty_json(&value));
    }
    match &value {
        J::Object(_) => Err("Complicated objects can be printed only with --json flag. Alternatively, you can try to inspect keys of the object with --keys flag".into()),
        J::Array(a) => {
            let mut lines = Vec::new();
            for x in a {
                match scalar_text(x) {
                    Some(t) => lines.push(t),
                    None => {
                        return Err("Printing array of non-string objects is supported only with --json flag.Alternatively, you can try to inspect keys of the object with --keys flag".into())
                    }
                }
            }
            lines.sort();
            Ok(lines.join("\n"))
        }
        other => Ok(scalar_text(other).unwrap_or_default()),
    }
}

pub(crate) fn major_keys(src: &str) -> Vec<String> {
    let mut out = vec![".".to_string(), "mode".to_string()];
    if let Ok(J::Object(root)) = config_map(src) {
        if let Some(J::Object(modes)) = root.get("mode") {
            let mut names: Vec<&String> = modes.keys().collect();
            names.sort();
            out.extend(names.into_iter().map(|m| format!("mode.{m}.binding")));
        }
    }
    out
}

pub(crate) fn all_keys(src: &str) -> Vec<String> {
    fn dump(v: &J, path: &str, out: &mut Vec<String>) {
        out.push(path.to_string());
        let child = |k: &str| {
            if path == "." {
                k.to_string()
            } else {
                format!("{path}.{k}")
            }
        };
        match v {
            J::Object(m) => {
                // sorted regardless of serde_json's `preserve_order` feature
                let mut ks: Vec<&String> = m.keys().collect();
                ks.sort();
                for k in ks {
                    dump(&m[k], &child(k), out);
                }
            }
            J::Array(a) => {
                for (i, x) in a.iter().enumerate() {
                    dump(x, &child(&i.to_string()), out);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    let map = config_map(src).unwrap_or_else(|_| {
        let mut root = Map::new();
        root.insert("mode".into(), J::Object(Map::new()));
        J::Object(root)
    });
    dump(&map, ".", &mut out);
    out
}
