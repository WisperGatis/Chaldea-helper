//! Arknights: Endfield operator & weapon data from DotGG API (English text, skills, talents, Lv.90 stats, icons).
use crate::search::{normalize, words_of, Searchable};
use anyhow::{Context, Result};
use regex::Regex;
use reqwest::Client;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use tracing::warn;

/// Operators and weapons for the Endfield commands, loaded together by `fetch_index`.
#[derive(Default)]
pub struct EndfieldIndex {
    pub chars: Vec<EndfieldCharEntry>,
    pub weapons: Vec<EndfieldWeaponEntry>,
}

/// One operator in autocomplete. `view` is the pre-built embed data.
pub struct EndfieldCharEntry {
    pub id: String,
    pub name: String,
    pub rarity: u8,
    pub class: String,
    pub element: String,
    pub weapon_type: String,
    order: u64,
    haystack: String,
    words: Vec<String>,
    name_norm: String,
    pub view: EndfieldCharView,
}

impl Searchable for EndfieldCharEntry {
    fn words(&self) -> &[String] { &self.words }
    fn haystack(&self) -> &str { &self.haystack }
    fn name_norm(&self) -> &str { &self.name_norm }
    fn order(&self) -> u64 { self.order }
}

/// One skill, talent group, or ultimate on an operator's page.
pub struct EfSkill {
    pub label: String,
    pub name: String,
    pub desc: String,
    pub meta: String,
}

/// Everything the operator embed shows.
pub struct EndfieldCharView {
    pub name: String,
    pub url: String,
    pub rarity: u8,
    pub class: String,
    pub element: String,
    pub weapon_type: String,
    pub faction: String,
    pub stats: String,
    pub summary: String,
    pub thumb: Option<String>,
    pub portrait: String,
    pub skills: Vec<EfSkill>,
}

/// One weapon in autocomplete.
pub struct EndfieldWeaponEntry {
    pub id: String,
    pub name: String,
    pub rarity: u8,
    pub weapon_type: String,
    order: u64,
    haystack: String,
    words: Vec<String>,
    name_norm: String,
    pub view: EndfieldWeaponView,
}

impl Searchable for EndfieldWeaponEntry {
    fn words(&self) -> &[String] { &self.words }
    fn haystack(&self) -> &str { &self.haystack }
    fn name_norm(&self) -> &str { &self.name_norm }
    fn order(&self) -> u64 { self.order }
}

/// Everything the weapon embed shows. `skills` is a list of (name, description) pairs.
pub struct EndfieldWeaponView {
    pub name: String,
    pub url: String,
    pub rarity: u8,
    pub weapon_type: String,
    pub stats: String,
    pub skills: Vec<(String, String)>,
    pub lore: String,
    pub icon: Option<String>,
}

/// Reads a JSON string as &str, or "" if it isn't one.
fn st(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

/// Rarity can come as a number or a numeric string. Anything unreadable becomes 0.
fn parse_u8_val(v: &Value) -> u8 {
    v.as_u64()
        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        .unwrap_or(0) as u8
}

/// Some fields arrive as a JSON object and others as a string containing JSON. This accepts both.
fn parse_obj_or_json_str(v: &Value) -> Option<Value> {
    if v.is_object() {
        Some(v.clone())
    } else if let Some(s) = v.as_str() {
        serde_json::from_str::<Value>(s).ok()
    } else {
        None
    }
}

/// Cleans Endfield description markup: fills `{var:format}` placeholders from the skill's
/// numbers, turns highlighted tags into bold, and removes leftover tags.
struct Cleaner {
    bold_re: Regex,
    tag_re: Regex,
    var_re: Regex,
}

impl Cleaner {
    fn new() -> Self {
        Self {
            bold_re: Regex::new(r"<(?:@ba\.(?:vup|key|fire|ice|elec|nature|physical|poise)|#ba\.[^>]*)>([^<]*)</>").unwrap(),
            tag_re: Regex::new(r"</?(?:[@$#][a-zA-Z0-9._-]+)?>").unwrap(),
            var_re: Regex::new(r"\{(-?)([^}:]+)(?::([^}]+))?\}").unwrap(),
        }
    }

    /// Formats one number. A format with '%' shows a percentage. "0" or whole values print
    /// without decimals. Anything else gets one decimal place.
    fn fmt_val(val: f64, fmt: &str) -> String {
        if fmt.contains('%') {
            let pct = val * 100.0;
            if fmt.contains(".0") || fmt.contains(".1") {
                format!("{pct:.1}%")
            } else {
                format!("{}%", pct.round() as i64)
            }
        } else if fmt == "0" || val.fract().abs() < 1e-6 {
            format!("{}", val.round() as i64)
        } else {
            format!("{val:.1}")
        }
    }

    /// Renders a description with one value per placeholder (used for a single level).
    fn clean(&self, raw: &str, vars: &HashMap<String, f64>) -> String {
        let s = raw.replace("\\n", "\n");
        let s = self.var_re.replace_all(&s, |caps: &regex::Captures| {
            let neg = &caps[1] == "-";
            let key = caps[2].to_lowercase();
            let Some(&raw_val) = vars.get(&key) else {
                return caps[0].to_string();
            };
            let val = if neg { -raw_val } else { raw_val };
            let fmt = caps.get(3).map(|m| m.as_str()).unwrap_or("");
            Self::fmt_val(val, fmt)
        });
        let s = self.bold_re.replace_all(&s, "**$1**");
        let s = self.tag_re.replace_all(&s, "");
        s.trim().to_string()
    }

    /// Like `clean`, but shows "first → max" when a value changes between level 1 and max level.
    fn clean_range(&self, raw: &str, v1: &HashMap<String, f64>, v_max: &HashMap<String, f64>) -> String {
        let s = raw.replace("\\n", "\n");
        let s = self.var_re.replace_all(&s, |caps: &regex::Captures| {
            let neg = &caps[1] == "-";
            let key = caps[2].to_lowercase();
            let Some(&raw1) = v1.get(&key) else {
                return caps[0].to_string();
            };
            let fmt = caps.get(3).map(|m| m.as_str()).unwrap_or("");
            let s1 = Self::fmt_val(if neg { -raw1 } else { raw1 }, fmt);
            if let Some(&raw_m) = v_max.get(&key) {
                let sm = Self::fmt_val(if neg { -raw_m } else { raw_m }, fmt);
                if sm != s1 {
                    return format!("{s1} → {sm}");
                }
            }
            s1
        });
        let s = self.bold_re.replace_all(&s, "**$1**");
        let s = self.tag_re.replace_all(&s, "");
        s.trim().to_string()
    }
}

/// Turns a JSON object of numbers (or numeric strings) into a map with lowercase keys.
fn json_map_to_f64(v: &Value) -> HashMap<String, f64> {
    let mut map = HashMap::new();
    if let Some(obj) = v.as_object() {
        for (k, val) in obj {
            if let Some(n) = val.as_f64().or_else(|| val.as_str().and_then(|s| s.parse().ok())) {
                map.insert(k.to_lowercase(), n);
            }
        }
    }
    map
}

/// Picks the placeholder values for a skill, using the newest source the data has. It tries
/// `descriptionVariables`, then the last level's `stats`, then its `blackboard`.
fn latest_vars(skill: &Value) -> HashMap<String, f64> {
    if let Some(arr) = skill["descriptionVariables"].as_array() {
        if let Some(last) = arr.last() {
            let m = json_map_to_f64(&last["variables"]);
            if !m.is_empty() {
                return m;
            }
        }
    } else if skill["descriptionVariables"].is_object() {
        let m = json_map_to_f64(&skill["descriptionVariables"]);
        if !m.is_empty() {
            return m;
        }
    }
    if let Some(last) = skill["levels"].as_array().and_then(|a| a.last()) {
        let m = json_map_to_f64(&last["stats"]);
        if !m.is_empty() {
            return m;
        }
        return json_map_to_f64(&last["blackboard"]);
    }
    HashMap::new()
}

/// Gives each skill type a sort position (basic, battle, combo, ultimate) and a display label.
fn skill_order_and_label(skill_type: &str) -> (u8, &'static str) {
    match skill_type {
        "Normal Attack" => (0, "Basic Attack"),
        "Normal Skill" => (1, "Battle Skill"),
        "Combo Skill" => (2, "Combo Skill"),
        "Ultimate Skill" => (3, "Ultimate"),
        _ => (4, "Skill"),
    }
}

/// Builds the operator list: stats, skills, talents, and search text for each operator.
fn parse_chars(v: &Value) -> Result<Vec<EndfieldCharEntry>> {
    let arr = v.as_array().context("endfield characters was not a JSON array")?;
    let cleaner = Cleaner::new();
    let mut out = Vec::with_capacity(arr.len());

    for (idx, c) in arr.iter().enumerate() {
        let id = st(&c["id"]).to_string();
        let name = st(&c["name"]).to_string();
        if id.is_empty() || name.is_empty() {
            continue;
        }
        let rarity = parse_u8_val(&c["rarity"]);
        let class = st(&c["profession"]).to_string();
        let element = st(&c["elementName"]).to_string();
        let weapon_type = st(&c["weaponTypeName"]).to_string();
        let faction = st(&c["faction"]).to_string();
        let slug = st(&c["slug"]);
        let url = if slug.is_empty() {
            "https://endfield.gg/operators/".to_string()
        } else {
            format!("https://endfield.gg/operators/{slug}/")
        };

        let stats = parse_obj_or_json_str(&c["maxStats"])
            .map(|ms| {
                let lv = ms["level"].as_u64().unwrap_or(90);
                let hp = ms["maxHp"].as_f64().unwrap_or(0.0).round() as i64;
                let atk = ms["atk"].as_f64().unwrap_or(0.0).round() as i64;
                let def = ms["def"].as_f64().unwrap_or(0.0).round() as i64;
                format!("Lv.{lv}: **HP {hp}** · **ATK {atk}** · **DEF {def}**")
            })
            .unwrap_or_default();

        let summary = st(&c["description"]).to_string();
        let icon_id = st(&c["iconId"]);
        let thumb = if icon_id.is_empty() {
            None
        } else {
            Some(format!("https://static.dotgg.gg/endfield/item/{icon_id}.webp"))
        };
        let portrait = format!("https://static.dotgg.gg/endfield/characters/{id}.webp");

        // Deduplicate combat skills by groupId (one per group, the first seen) and order them canonically.
        let mut raw_skills: Vec<(u8, EfSkill)> = Vec::new();
        let mut seen_groups = Vec::new();
        if let Some(sk_arr) = c["skills"].as_array() {
            for sk in sk_arr {
                let raw_desc = st(&sk["description"]);
                let sname = st(&sk["name"]);
                if raw_desc.is_empty() || sname.is_empty() {
                    continue;
                }
                let group = st(&sk["groupId"]);
                let key = if group.is_empty() { st(&sk["id"]) } else { group };
                if seen_groups.iter().any(|g| g == key) {
                    continue;
                }
                seen_groups.push(key.to_string());

                let (ord, label) = skill_order_and_label(st(&sk["skillTypeName"]));
                let vars = latest_vars(sk);
                let desc = cleaner.clean(raw_desc, &vars);
                if desc.is_empty() {
                    continue;
                }
                let mut meta_parts = Vec::new();
                if let Some(cd) = sk["cooldown"].as_f64().filter(|&x| x > 0.0) {
                    meta_parts.push(format!("CD {cd:.0}s"));
                }
                if let Some(cost) = sk["costValue"].as_f64().filter(|&x| x > 0.0) {
                    meta_parts.push(format!("Cost {cost:.0}"));
                }
                raw_skills.push((
                    ord,
                    EfSkill {
                        label: label.into(),
                        name: sname.to_string(),
                        desc,
                        meta: meta_parts.join(" · "),
                    },
                ));
            }
        }
        raw_skills.sort_by_key(|(ord, _)| *ord);
        let mut skills: Vec<EfSkill> = raw_skills.into_iter().map(|(_, s)| s).collect();

        // Talents: for each talent slot (index), keep the highest level version. BTreeMap keeps
        // the slots in order.
        if let Some(t_arr) = c["talents"].as_array() {
            let mut best: BTreeMap<u64, (u64, &Value)> = BTreeMap::new();
            for t in t_arr {
                let tidx = t["index"].as_u64().unwrap_or(0);
                let tlv = t["level"].as_u64().unwrap_or(0);
                if best.get(&tidx).map(|(prev, _)| tlv >= *prev).unwrap_or(true) {
                    best.insert(tidx, (tlv, t));
                }
            }
            let mut parts = Vec::new();
            for (_, (_, t)) in best {
                let tname = st(&t["name"]);
                let vars = latest_vars(t);
                let tdesc = cleaner.clean(st(&t["description"]), &vars);
                if !tname.is_empty() && !tdesc.is_empty() {
                    parts.push(format!("**{tname}**\n{tdesc}"));
                }
            }
            if !parts.is_empty() {
                skills.push(EfSkill {
                    label: "Talents".into(),
                    name: "Operator Talents".into(),
                    desc: parts.join("\n\n"),
                    meta: String::new(),
                });
            }
        }

        // Search text includes the internal codename, so either name works.
        let codename = st(&c["codename"]);
        let order = (rarity as u64) * 1000 + (idx as u64);
        let text = format!("{name} {codename} {class} {element} {weapon_type} {faction} {rarity}star");
        let view = EndfieldCharView {
            name: name.clone(),
            url,
            rarity,
            class: class.clone(),
            element: element.clone(),
            weapon_type: weapon_type.clone(),
            faction,
            stats,
            summary,
            thumb,
            portrait,
            skills,
        };
        out.push(EndfieldCharEntry {
            id,
            order,
            words: words_of(&text),
            haystack: normalize(&text),
            name_norm: normalize(&name),
            name,
            rarity,
            class,
            element,
            weapon_type,
            view,
        });
    }
    Ok(out)
}

/// Builds the weapon list. Each weapon's skills are shown with their values from level 1 to max.
fn parse_weapons(v: &Value) -> Result<Vec<EndfieldWeaponEntry>> {
    let arr = v.as_array().context("endfield weapons was not a JSON array")?;
    let cleaner = Cleaner::new();
    let mut out = Vec::with_capacity(arr.len());

    for (idx, w) in arr.iter().enumerate() {
        let id = st(&w["id"]).to_string();
        let name = st(&w["name"]).to_string();
        if id.is_empty() || name.is_empty() {
            continue;
        }
        let rarity = parse_u8_val(&w["rarity"]);
        let weapon_type = st(&w["weaponTypeName"]).to_string();
        let slug = st(&w["slug"]);
        let url = if slug.is_empty() {
            "https://endfield.gg/weapons/".to_string()
        } else {
            format!("https://endfield.gg/weapons/{slug}/")
        };

        let stats = parse_obj_or_json_str(&w["maxStats"])
            .map(|ms| {
                let lv = ms["level"].as_u64().unwrap_or(90);
                let atk = ms["atk"].as_f64().unwrap_or(0.0).round() as i64;
                format!("Lv.{lv}: **ATK {atk}**")
            })
            .unwrap_or_default();

        let mut skills = Vec::new();
        if let Some(sk_arr) = w["skills"].as_array() {
            for sk in sk_arr {
                let sname = st(&sk["name"]).to_string();
                let raw_desc = st(&sk["description"]);
                if sname.is_empty() || raw_desc.is_empty() {
                    continue;
                }
                let levels = sk["levels"].as_array();
                let v1 = levels
                    .and_then(|a| a.first())
                    .map(|l| json_map_to_f64(&l["blackboard"]))
                    .unwrap_or_default();
                let v_max = levels
                    .and_then(|a| a.last())
                    .map(|l| json_map_to_f64(&l["blackboard"]))
                    .unwrap_or_default();
                let desc = cleaner.clean_range(raw_desc, &v1, &v_max);
                if !desc.is_empty() {
                    skills.push((sname, desc));
                }
            }
        }

        let lore = st(&w["description"]).to_string();
        let icon_id = st(&w["iconId"]);
        let icon = if icon_id.is_empty() {
            None
        } else {
            Some(format!("https://static.dotgg.gg/endfield/item/{icon_id}.webp"))
        };

        let order = (rarity as u64) * 1000 + (idx as u64);
        let text = format!("{name} {weapon_type} {rarity}star");
        let view = EndfieldWeaponView {
            name: name.clone(),
            url,
            rarity,
            weapon_type: weapon_type.clone(),
            stats,
            skills,
            lore,
            icon,
        };
        out.push(EndfieldWeaponEntry {
            id,
            order,
            words: words_of(&text),
            haystack: normalize(&text),
            name_norm: normalize(&name),
            name,
            rarity,
            weapon_type,
            view,
        });
    }
    Ok(out)
}

/// Downloads operators and weapons in parallel. Operators are required. Weapons are optional,
/// so a weapon failure is logged and the operator list still loads.
pub async fn fetch_index(http: &Client, base: &str) -> Result<EndfieldIndex> {
    let chars_fut = async {
        http.get(format!("{base}/cgfw/getgacha?game=endfield&type=characters"))
            .send().await?.error_for_status()?
            .json::<Value>().await.context("endfield characters was not JSON")
    };
    let weps_fut = async {
        http.get(format!("{base}/cgfw/getgacha?game=endfield&type=weapons"))
            .send().await?.error_for_status()?
            .json::<Value>().await.context("endfield weapons was not JSON")
    };
    let (chars_res, weps_res) = tokio::join!(chars_fut, weps_fut);
    let chars = parse_chars(&chars_res?)?;
    let weapons = match weps_res.and_then(|v| parse_weapons(&v)) {
        Ok(w) => w,
        Err(e) => {
            warn!("endfield weapon list load failed: {e:#}");
            Vec::new()
        }
    };
    Ok(EndfieldIndex { chars, weapons })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::search;

    #[test]
    fn cleans_endfield_tags_and_ranges() {
        let c = Cleaner::new();
        let mut v1 = HashMap::new();
        v1.insert("atk".into(), 0.05);
        let mut v9 = HashMap::new();
        v9.insert("atk".into(), 0.39);
        assert_eq!(c.clean_range("ATK <@ba.vup>+{atk:0.0%}</>", &v1, &v9), "ATK **+5.0% → 39.0%**");
    }

    #[tokio::test]
    #[ignore] // network: cargo test endfield::tests::live -- --ignored --nocapture
    async fn live() {
        let http = Client::new();
        let idx = fetch_index(&http, "https://api.dotgg.gg").await.unwrap();
        println!("Endfield -> {} chars, {} weapons", idx.chars.len(), idx.weapons.len());
        assert!(idx.chars.len() > 20);
        assert!(idx.weapons.len() > 50);
        let raw_tag = Regex::new(r"</?[@$#]ba\.|\{[a-z0-9_]+(?::[^}]+)?\}").unwrap();
        let ch = search(&idx.chars, "laevatain", 1)[0];
        println!("=== {} | ★{} {} {} ({}) | {} ===", ch.view.name, ch.view.rarity, ch.view.class, ch.view.element, ch.view.weapon_type, ch.view.stats);
        assert!(ch.view.skills.len() >= 4);
        for sk in &ch.view.skills {
            assert!(!raw_tag.is_match(&sk.desc), "raw tag/var in {}: {}", sk.name, sk.desc);
            println!("  [{}] {} | {} (len={})", sk.label, sk.name, sk.meta, sk.desc.chars().count());
        }
        let w = search(&idx.weapons, "exemplar", 1)[0];
        println!("=== WEAPON {} | ★{} {} | {} ===", w.view.name, w.view.rarity, w.view.weapon_type, w.view.stats);
        assert!(!w.view.stats.is_empty());
        assert!(!w.view.skills.is_empty());
        for (sn, sd) in &w.view.skills {
            assert!(!raw_tag.is_match(sd), "raw tag/var in {} {}: {}", w.view.name, sn, sd);
            println!("  [{}] {}", sn, sd);
        }
    }
}
