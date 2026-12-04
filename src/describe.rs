//! Builds English effect text from Atlas Academy's structured function data.
//! Free and offline: used for JP-only servants whose `detail` is still Japanese.
use serde_json::Value;

fn pct(permille: f64) -> String {
    num(permille / 10.0) + "%"
}

fn num(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 { format!("{}", v.round() as i64) } else { format!("{v:.1}") }
}

fn humanize(s: &str) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if c.is_uppercase() && i > 0 { out.push(' '); }
        out.extend(if i == 0 { c.to_uppercase().collect::<Vec<_>>() } else { c.to_lowercase().collect() });
    }
    out
}

fn target(t: &str) -> String {
    match t {
        "self" => "Self".into(),
        "ptOne" => "One ally".into(),
        "ptAll" => "All allies".into(),
        "ptOther" => "Other allies".into(),
        "ptOtherFull" | "ptFull" => "Party (incl. backline)".into(),
        "ptselectOneSub" => "One backline ally".into(),
        "enemy" => "One enemy".into(),
        "enemyAll" => "All enemies".into(),
        "enemyOther" => "Other enemies".into(),
        "enemyFull" | "enemyOtherFull" => "All enemies (incl. backline)".into(),
        other => humanize(other),
    }
}

/// Value at the first and last level, formatted by `f`; "a → b" when they differ.
fn range(f: &Value, key: &str, fmt: impl Fn(f64) -> String) -> Option<String> {
    let sv = f["svals"].as_array()?;
    let a = sv.first()?[key].as_f64()?;
    let b = sv.last()?[key].as_f64().unwrap_or(a);
    Some(if (a - b).abs() < 1e-9 { fmt(a) } else { format!("{} → {}", fmt(a), fmt(b)) })
}

/// `oc`: the noble phantasm's effects may scale with Overcharge.
pub fn describe(functions: &Value, oc: bool) -> String {
    let mut lines = Vec::new();
    for f in functions.as_array().map(|a| a.as_slice()).unwrap_or(&[]) {
        let ft = f["funcType"].as_str().unwrap_or("");
        if ft == "none" || ft.is_empty() {
            continue;
        }
        let who = target(f["funcTargetType"].as_str().unwrap_or(""));
        let first = f["svals"].get(0).cloned().unwrap_or(Value::Null);
        let chance = first["Rate"].as_i64().filter(|r| (1..1000).contains(r)).map(|r| format!("{}% chance: ", r / 10)).unwrap_or_default();

        let body = if ft.starts_with("addState") {
            let mut parts = Vec::new();
            for b in f["buffs"].as_array().map(|a| a.as_slice()).unwrap_or(&[]) {
                let name = b["name"].as_str().unwrap_or("?");
                let ty = b["type"].as_str().unwrap_or("");
                let flat = ["upDamageplus", "downDamageplus", "regainHp", "reduceHp", "guts"].contains(&ty);
                let valued = ty.starts_with("up") || ty.starts_with("down") || ty.starts_with("regain") || flat;
                let val = if valued && first["Value"].as_f64().map_or(false, |v| v != 0.0) {
                    range(f, "Value", |v| if flat { num(v) } else { pct(v) }).map(|v| format!(" {v}"))
                } else { None };
                parts.push(format!("{name}{}", val.unwrap_or_default()));
            }
            if parts.is_empty() {
                parts.push(f["funcPopupText"].as_str().filter(|t| t.is_ascii()).unwrap_or("Status effect").to_string());
            }
            let mut dur = Vec::new();
            if let Some(t) = first["Turn"].as_i64().filter(|t| *t > 0) { dur.push(format!("{t} turn{}", if t > 1 { "s" } else { "" })); }
            if let Some(c) = first["Count"].as_i64().filter(|c| *c > 0) { dur.push(format!("{c} time{}", if c > 1 { "s" } else { "" })); }
            let dur = if dur.is_empty() { String::new() } else { format!(" ({})", dur.join(", ")) };
            format!("{}{dur}", parts.join(" + "))
        } else if ft.starts_with("damageNp") || ft == "damage" {
            let pierce = if ft.contains("Pierce") { ", ignores DEF" } else { "" };
            match range(f, "Value", pct) {
                Some(v) if ft.starts_with("damageNp") => format!("Deal damage ({v} NP damage{pierce})"),
                _ => format!("Deal damage{pierce}"),
            }
        } else {
            match ft {
                "gainNp" => format!("Gain NP gauge {}", range(f, "Value", |v| pct(v / 10.0)).unwrap_or_default()),
                "gainNpFromTargets" | "gainNpBuffIndividualSum" => "Gain NP gauge".into(),
                "gainStar" => format!("Gain critical stars {}", range(f, "Value", num).unwrap_or_default()),
                "gainHp" => format!("Restore HP {}", range(f, "Value", num).unwrap_or_default()),
                "gainHpPer" => format!("Restore HP {}", range(f, "Value", pct).unwrap_or_default()),
                "lossHp" | "lossHpSafe" => format!("Reduce HP {}", range(f, "Value", num).unwrap_or_default()),
                "hastenNpturn" => format!("Increase NP charge by {}", range(f, "Value", num).unwrap_or_default()),
                "delayNpturn" => format!("Reduce NP charge by {}", range(f, "Value", num).unwrap_or_default()),
                "shortenSkill" => format!("Reduce skill cooldowns by {}", range(f, "Value", num).unwrap_or_default()),
                "extendSkill" => format!("Extend skill cooldowns by {}", range(f, "Value", num).unwrap_or_default()),
                "subState" => "Remove effects".into(),
                "instantDeath" => "Chance of instant death".into(),
                "gainMultiplyNp" => "Multiply NP gauge".into(),
                _ => humanize(ft),
            }
        };
        let body = body.trim().to_string();
        lines.push(format!("• **{who}:** {chance}{body}"));
    }
    let mut text = lines.join("\n");
    if oc {
        text.push_str("\n*Some effects get stronger with Overcharge.*");
    }
    text
}
