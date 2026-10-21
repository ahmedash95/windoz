//! Replays AeroSpace's recorded AX dumps (MIT, https://github.com/nikitabobko/AeroSpace/tree/main/axDumps,
//! converted to a compact JSON fixture) through the ported classifier.

use serde_json::Value;
use windoz_macos::classify::{
    classify, is_dialog_heuristic, ActivationPolicy, AxWindowAttrs, ButtonAttrs, ClassifyInput,
    KnownApp, WindowLevel,
};
use windoz_types::WindowKind;

fn s(v: &Value) -> Option<String> {
    v.as_str().map(str::to_owned)
}

fn button(v: &Value) -> Option<ButtonAttrs> {
    if v.is_null() {
        None
    } else {
        Some(ButtonAttrs {
            enabled: v["enabled"].as_bool(),
        })
    }
}

fn level(v: &Value) -> Option<WindowLevel> {
    match v {
        Value::String(s) if s == "normalWindow" => Some(WindowLevel::Normal),
        Value::String(s) if s == "alwaysOnTopWindow" => Some(WindowLevel::AlwaysOnTop),
        Value::Number(n) => n.as_i64().map(WindowLevel::from_layer),
        Value::Null => None,
        other => panic!("unexpected window level {other}"),
    }
}

#[test]
fn aerospace_ax_dumps_classify_identically() {
    let raw = include_str!("fixtures/aerospace_ax_dumps.json");
    let dumps: Vec<Value> = serde_json::from_str(raw).expect("fixture parses");
    assert!(dumps.len() > 100);
    let mut failures = Vec::new();
    for d in &dumps {
        let attrs = AxWindowAttrs {
            subrole: s(&d["subrole"]),
            title: s(&d["title"]),
            identifier: s(&d["identifier"]),
            focused: d["focused"].as_bool(),
            main: d["main"].as_bool(),
            close_button: button(&d["close_button"]),
            fullscreen_button: button(&d["fullscreen_button"]),
            zoom_button: button(&d["zoom_button"]),
            minimize_button: button(&d["minimize_button"]),
            window_id: d["window_id"].as_u64().map(|v| v as u32),
            app_focused_window_id: d["app_focused_window_id"].as_u64().map(|v| v as u32),
        };
        let policy = match d["activation_policy"].as_str() {
            Some("regular") => ActivationPolicy::Regular,
            Some("accessory") => ActivationPolicy::Accessory,
            _ => ActivationPolicy::Prohibited,
        };
        let bundle = d["bundle_id"].as_str();
        let lvl = level(&d["window_level"]);
        let got = classify(&ClassifyInput {
            attrs: &attrs,
            bundle_id: bundle,
            activation_policy: policy,
            window_level: lvl,
        });
        let expected = match d["expected_type"].as_str() {
            Some("window") => WindowKind::Tileable,
            Some("dialog") => WindowKind::Dialog,
            Some("popup") => WindowKind::Popup,
            other => panic!("bad expected type {other:?}"),
        };
        let is_dialog =
            is_dialog_heuristic(&attrs, bundle.and_then(KnownApp::from_bundle_id), lvl).is_some();
        let expected_dialog = d["expected_is_dialog"].as_bool().expect("bool");
        if got.kind != expected || is_dialog != expected_dialog {
            failures.push(format!(
                "{}: got {:?}/dialog={} ({}), expected {:?}/dialog={}",
                d["file"], got.kind, is_dialog, got.reason, expected, expected_dialog
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} mismatches:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
