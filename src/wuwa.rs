//! Wuthering Waves Resonator & Weapon data from nanoka.cc (English text, portraits, icons, multi-lang search).
use crate::search::{normalize, words_of, Searchable};
use anyhow::{anyhow, Context, Result};
use regex::Regex;
use reqwest::Client;
use serde_json::Value;
use tracing::warn;

/// Resonators and weapons, with the data `version` they came from.
#[derive(Default)]
pub struct WuwaIndex {
    pub version: String,
    pub chars: Vec<WuwaEntry>,
    pub weapons: Vec<WeaponEntry>,
}

/// One resonator in autocomplete. `order` is the numeric id, so newer resonators rank first in ties.
pub struct WuwaEntry {
    pub id: String,
    pub name: String,
    pub jp_name: Option<String>,
    pub rarity: u8,
    pub element: &'static str,
    pub weapon: &'static str,
    order: u64,
    haystack: String,
    words: Vec<String>,
    name_norm: String,
}

impl Searchable for WuwaEntry {
    fn words(&self) -> &[String] { &self.words }
    fn haystack(&self) -> &str { &self.haystack }
    fn name_norm(&self) -> &str { &self.name_norm }
    fn order(&self) -> u64 { self.order }
}

/// One weapon in autocomplete. Cosmetic Projections are excluded when the list is built.
pub struct WeaponEntry {
    pub id: String,
    pub name: String,
    pub jp_name: Option<String>,
    pub rarity: u8,
    pub weapon_type: &'static str,
    order: u64,
    haystack: String,
    words: Vec<String>,
    name_norm: String,
}

impl Searchable for WeaponEntry {
    fn words(&self) -> &[String] { &self.words }
    fn haystack(&self) -> &str { &self.haystack }
    fn name_norm(&self) -> &str { &self.name_norm }
    fn order(&self) -> u64 { self.order }
}

/// Everything the weapon embed shows.
pub struct WeaponView {
    pub name: String,
    pub jp_name: Option<String>,
    pub url: String,
    pub rarity: u8,
    pub weapon_type: &'static str,
    pub stats: String,
    pub effect_name: String,
    pub effect_desc: String,
    pub lore: String,
    pub icon: Option<String>,
}

/// One skill row in the resonator embed.
pub struct Skill {
    pub label: String,
    pub name: String,
    pub desc: String,
    pub icon: Option<String>,
}

/// Everything the resonator embed shows.
pub struct WuwaView {
    pub name: String,
    pub jp_name: Option<String>,
    pub url: String,
    pub rarity: u8,
    pub element: &'static str,
    pub weapon: &'static str,
    pub title: String,
    pub region: String,
    pub thumb: Option<String>,
    pub portrait: Option<String>,
    pub skills: Vec<Skill>,
}

fn st(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

/// Weapon type code to name (1 to 5). Anything else becomes "Weapon".
fn weapon_label(id: u64) -> &'static str {
    match id {
        1 => "Broadblade",
        2 => "Sword",
        3 => "Pistols",
        4 => "Gauntlets",
        5 => "Rectifier",
        _ => "Weapon",
    }
}

/// Element code to name (1 to 6). Anything else becomes "Unknown".
fn element_label(id: u64) -> &'static str {
    match id {
        1 => "Glacio",
        2 => "Fusion",
        3 => "Electro",
        4 => "Aero",
        5 => "Spectro",
        6 => "Havoc",
        _ => "Unknown",
    }
}

/// Converts an Unreal asset path (`/Game/Aki/UI/...`) into the URL of the matching webp on our
/// asset host. Anything after the first `.` (the object name) is dropped.
fn asset_url(base: &str, unreal_path: &str) -> Option<String> {
    let rel = unreal_path
        .strip_prefix("/Game/Aki/UI/")
        .or_else(|| unreal_path.strip_prefix('/'))?;
    let without_obj = rel.split('.').next().unwrap_or(rel);
    if without_obj.is_empty() {
        None
    } else {
        Some(format!("{base}/assets/ww/{without_obj}.webp"))
    }
}

/// The two Rovers are told apart by their icon: `_4_UI` is the male model, `_5_UI` is female.
/// The second value is extra search text (Chinese/Japanese names).
fn display_name(raw_name: &str, icon: &str) -> (String, &'static str) {
    if raw_name.starts_with("Rover") {
        if icon.contains("_4_UI") {
            (format!("{raw_name} (Male)"), "Male Rover 漂泊者")
        } else if icon.contains("_5_UI") {
            (format!("{raw_name} (Female)"), "Female Rover 漂泊者")
        } else {
            (raw_name.to_string(), "漂泊者")
        }
    } else {
        (raw_name.to_string(), "")
    }
}

/// Builds the resonator list from the nanoka object (keyed by id).
fn parse_chars(v: &Value) -> Result<Vec<WuwaEntry>> {
    let obj = v.as_object().context("wuwa character list was not a JSON object")?;
    let mut out = Vec::with_capacity(obj.len());
    for (id, c) in obj {
        let raw_en = st(&c["en"]);
        if raw_en.is_empty() {
            continue;
        }
        let icon = st(&c["icon"]);
        let (name, extra_rover) = display_name(raw_en, icon);
        let ja = st(&c["ja"]);
        let zh = st(&c["zh"]);
        let ko = st(&c["ko"]);
        let nick = st(&c["nickname"]);
        let rarity = c["rank"].as_u64().unwrap_or(4) as u8;
        let weapon = weapon_label(c["weapon"].as_u64().unwrap_or(0));
        let element = element_label(c["element"].as_u64().unwrap_or(0));
        let order = id.parse::<u64>().unwrap_or(0);
        let text = format!("{name} {extra_rover} {nick} {ja} {zh} {ko} {element} {weapon} {rarity}star");
        out.push(WuwaEntry {
            id: id.clone(),
            order,
            words: words_of(&text),
            haystack: normalize(&text),
            name_norm: normalize(&name),
            name,
            jp_name: if ja.is_empty() { None } else { Some(ja.to_string()) },
            rarity,
            element,
            weapon,
        });
    }
    Ok(out)
}

fn parse_weapons(v: &Value) -> Result<Vec<WeaponEntry>> {
    let obj = v.as_object().context("wuwa weapon list was not a JSON object")?;
    let mut out = Vec::with_capacity(obj.len());
    for (id, w) in obj {
        // Skip cosmetic weapon Projections (8xxxxxxx). Those are skins, not real weapons.
        if id.starts_with('8') {
            continue;
        }
        let name = st(&w["en"]).to_string();
        if name.is_empty() {
            continue;
        }
        let ja = st(&w["ja"]);
        let zh = st(&w["zh"]);
        let ko = st(&w["ko"]);
        let rarity = w["rank"].as_u64().unwrap_or(4) as u8;
        let weapon_type = weapon_label(w["type"].as_u64().unwrap_or(0));
        let order = (rarity as u64) * 100_000_000 + id.parse::<u64>().unwrap_or(0);
        let text = format!("{name} {ja} {zh} {ko} {weapon_type} {rarity}star");
        out.push(WeaponEntry {
            id: id.clone(),
            order,
            words: words_of(&text),
            haystack: normalize(&text),
            name_norm: normalize(&name),
            name,
            jp_name: if ja.is_empty() { None } else { Some(ja.to_string()) },
            rarity,
            weapon_type,
        });
    }
    Ok(out)
}

/// Looks up the current WuWa data version, then downloads resonators and weapons in parallel.
/// Resonators are required. Weapons are optional.
pub async fn fetch_index(http: &Client, base: &str) -> Result<WuwaIndex> {
    let manifest: Value = http
        .get(format!("{base}/manifest.json"))
        .send().await?.error_for_status()?
        .json().await.context("nanoka manifest was not JSON")?;
    let ww = &manifest["ww"];
    let version = ww["live"]
        .as_str()
        .or_else(|| ww["latest"].as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("no ww version in nanoka manifest"))?
        .to_string();

    let chars_fut = async {
        http.get(format!("{base}/ww/{version}/character.json"))
            .send().await?.error_for_status()?
            .json::<Value>().await.context("wuwa character list was not JSON")
    };
    let weps_fut = async {
        http.get(format!("{base}/ww/{version}/weapon.json"))
            .send().await?.error_for_status()?
            .json::<Value>().await.context("wuwa weapon list was not JSON")
    };
    let (chars_res, weps_res) = tokio::join!(chars_fut, weps_fut);
    let chars = parse_chars(&chars_res?)?;
    let weapons = match weps_res.and_then(|v| parse_weapons(&v)) {
        Ok(w) => w,
        Err(e) => {
            warn!("wuwa weapon list load failed: {e:#}");
            Vec::new()
        }
    };
    Ok(WuwaIndex { version, chars, weapons })
}

/// Turns WuWa skill text into Discord text. `{0}`, `{1}`... are filled from the skill's parameter
/// list. Title spans become bold. Input tags like `{Cus:Ipt,...}` are reduced to the PC key name.
struct Formatter {
    title_re: Regex,
    cus_ipt_re: Regex,
    cus_sap_re: Regex,
    param_re: Regex,
    tag_re: Regex,
}

impl Formatter {
    fn new() -> Self {
        Self {
            title_re: Regex::new(r"(?s)<size=\d+><color=Title>(.*?)</color></size>").unwrap(),
            cus_ipt_re: Regex::new(r"\{Cus:Ipt,[^}]*PC=([^\s}]+)[^}]*\}").unwrap(),
            cus_sap_re: Regex::new(r"\{Cus:Sap,[^}]*P=([^\s}]+)[^}]*\}").unwrap(),
            param_re: Regex::new(r"\{(\d+)\}").unwrap(),
            tag_re: Regex::new(r"</?[a-zA-Z_][^>]*>").unwrap(),
        }
    }

    fn format(&self, raw: &str, params: &[String]) -> String {
        let s = raw.replace("\\n", "\n");
        let s = self.title_re.replace_all(&s, "**$1**");
        let s = self.cus_ipt_re.replace_all(&s, "$1");
        let s = self.cus_sap_re.replace_all(&s, "$1");
        let s = self.param_re.replace_all(&s, |caps: &regex::Captures| {
            let idx = caps[1].parse::<usize>().ok();
            idx.and_then(|i| params.get(i))
                .map(|v| format!("**{v}**"))
                .unwrap_or_else(|| caps[0].to_string())
        });
        let s = self.tag_re.replace_all(&s, "");
        s.trim().to_string()
    }
}

/// Builds the resonator embed. Skills are listed in a fixed order, and inherent skills are
/// combined into one entry at the end.
fn parse_view(base: &str, id: &str, c: &Value, jp_name: Option<String>) -> WuwaView {
    let fmt = Formatter::new();
    let icon_path = st(&c["icon"]);
    let (name, _) = display_name(st(&c["name"]), icon_path);
    let rarity = c["rarity"].as_u64().unwrap_or(4) as u8;
    let element = element_label(c["element"].as_u64().unwrap_or(0));
    let weapon = weapon_label(c["weapon"].as_u64().unwrap_or(0));
    // Some resonators have placeholder titles from a broken data import. Those are hidden.
    let raw_title = st(&c["nick_name"]);
    let title = if raw_title.contains("Customer Service") || raw_title.contains("error occurred") {
        String::new()
    } else {
        raw_title.to_string()
    };
    let info = &c["chara_info"];
    let region_parts: Vec<&str> = [st(&info["country"]), st(&info["influence"])]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();
    let region = region_parts.join(" · ");

    let thumb = asset_url(base, icon_path);
    let portrait = asset_url(base, st(&c["background"]));

    // Collect skills from skill_trees sorted by node key.
    let mut nodes: Vec<(u64, &Value)> = c["skill_trees"]
        .as_object()
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| Some((k.parse::<u64>().ok()?, v)))
                .collect()
        })
        .unwrap_or_default();
    nodes.sort_by_key(|(k, _)| *k);

    // Pulls (name, description, icon) from one skill, filling in its parameters.
    let extract = |sk: &Value| -> (String, String, Option<String>) {
        let sname = st(&sk["name"]).to_string();
        let params: Vec<String> = sk["param"]
            .as_array()
            .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
            .unwrap_or_default();
        let sdesc = fmt.format(st(&sk["desc"]), &params);
        let sicon = asset_url(base, st(&sk["icon"]));
        (sname, sdesc, sicon)
    };

    // Main skills in the in-game order. Each type is searched through all nodes.
    let mut skills = Vec::new();
    const ORDER: [&str; 6] = [
        "Normal Attack",
        "Resonance Skill",
        "Forte Circuit",
        "Resonance Liberation",
        "Intro Skill",
        "Outro Skill",
    ];
    for want in ORDER {
        for (_, node) in &nodes {
            let sk = &node["skill"];
            if sk["type"].as_str() != Some(want) {
                continue;
            }
            let (sname, sdesc, sicon) = extract(sk);
            if !sname.is_empty() && !sdesc.is_empty() {
                skills.push(Skill {
                    label: want.into(),
                    name: sname,
                    desc: sdesc,
                    icon: sicon,
                });
            }
        }
    }

    // Group Inherent Skills into one compact embed.
    let mut inherent_parts = Vec::new();
    let mut inherent_icon = None;
    for (_, node) in &nodes {
        let sk = &node["skill"];
        if sk["type"].as_str() != Some("Inherent Skill") {
            continue;
        }
        let (sname, sdesc, sicon) = extract(sk);
        if !sname.is_empty() && !sdesc.is_empty() {
            if inherent_icon.is_none() {
                inherent_icon = sicon;
            }
            inherent_parts.push(format!("**{sname}**\n{sdesc}"));
        }
    }
    if !inherent_parts.is_empty() {
        skills.push(Skill {
            label: "Inherent Skills".into(),
            name: "Passives".into(),
            desc: inherent_parts.join("\n\n"),
            icon: inherent_icon,
        });
    }

    WuwaView {
        name,
        jp_name,
        url: format!("https://ww.nanoka.cc/character/{id}"),
        rarity,
        element,
        weapon,
        title,
        region,
        thumb,
        portrait,
        skills,
    }
}

pub async fn fetch_view(
    http: &Client,
    base: &str,
    version: &str,
    id: &str,
    jp_name: Option<String>,
) -> Result<Option<WuwaView>> {
    let r = http
        .get(format!("{base}/ww/{version}/en/character/{id}.json"))
        .send()
        .await?;
    if r.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let c: Value = r.error_for_status()?.json().await.context("wuwa detail was not JSON")?;
    Ok(Some(parse_view(base, id, &c, jp_name)))
}

/// Weapon stat line at the highest level listed. Ratios (0–1) and percent values (0–100) are
/// shown as percentages. Anything else is shown as a whole number.
fn format_weapon_stats(stats: &Value) -> String {
    let Some(asc_map) = stats.as_object() else { return String::new() };
    let Some(max_asc) = asc_map
        .iter()
        .filter_map(|(k, v)| Some((k.parse::<u32>().ok()?, v)))
        .max_by_key(|(k, _)| *k)
        .map(|(_, v)| v)
        .and_then(|v| v.as_object())
    else {
        return String::new();
    };
    let Some((max_lv, arr)) = max_asc
        .iter()
        .filter_map(|(k, v)| Some((k.parse::<u32>().ok()?, v.as_array()?)))
        .max_by_key(|(k, _)| *k)
    else {
        return String::new();
    };
    let mut parts = Vec::new();
    for stat in arr {
        let name = st(&stat["name"]);
        let Some(val) = stat["value"].as_f64() else { continue };
        let is_ratio = stat["is_ratio"].as_bool().unwrap_or(false);
        let is_percent = stat["is_percent"].as_bool().unwrap_or(false);
        let formatted = if is_ratio {
            format!("{name} **{:.1}%**", val * 100.0)
        } else if is_percent {
            format!("{name} **{:.1}%**", val / 100.0)
        } else {
            format!("{name} **{}**", val.round() as i64)
        };
        parts.push(formatted);
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!("Lv.{max_lv}: {}", parts.join(" · "))
    }
}

/// Builds the weapon embed. Each parameter is either one value or a rank list. A rank list shows
/// "first → last" when the values differ.
fn parse_weapon_view(base: &str, id: &str, w: &Value, jp_name: Option<String>) -> WeaponView {
    let fmt = Formatter::new();
    let params: Vec<String> = w["param"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .map(|p| {
                    if let Some(ranks) = p.as_array() {
                        let first = ranks.first().and_then(|x| x.as_str()).unwrap_or("");
                        let last = ranks.last().and_then(|x| x.as_str()).unwrap_or("");
                        if !first.is_empty() && !last.is_empty() && first != last {
                            format!("{first} → {last}")
                        } else {
                            first.to_string()
                        }
                    } else {
                        st(p).to_string()
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    let effect_name = st(&w["effect_name"]).to_string();
    let effect_desc = fmt.format(st(&w["effect"]), &params);
    let lore = st(&w["desc"]).replace("\\n", "\n").trim().to_string();

    WeaponView {
        name: st(&w["name"]).to_string(),
        jp_name,
        url: format!("https://ww.nanoka.cc/weapon/{id}"),
        rarity: w["rarity"].as_u64().unwrap_or(4) as u8,
        weapon_type: weapon_label(w["type"].as_u64().unwrap_or(0)),
        stats: format_weapon_stats(&w["stats"]),
        effect_name,
        effect_desc,
        lore,
        icon: asset_url(base, st(&w["icon"])),
    }
}

pub async fn fetch_weapon_view(
    http: &Client,
    base: &str,
    version: &str,
    id: &str,
    jp_name: Option<String>,
) -> Result<Option<WeaponView>> {
    let r = http
        .get(format!("{base}/ww/{version}/en/weapon/{id}.json"))
        .send()
        .await?;
    if r.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let w: Value = r.error_for_status()?.json().await.context("wuwa weapon detail was not JSON")?;
    Ok(Some(parse_weapon_view(base, id, &w, jp_name)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::search;

    #[test]
    fn cleans_wuwa_markup_and_params() {
        let fmt = Formatter::new();
        let raw = "<size=40><color=Title>Basic Attack</color></size>\n{Cus:Ipt,Touch=Tap PC=Press Gamepad=Press} to deal <color=Dark>Havoc DMG</color> equal to {0} and gain <SapTag=0>{1}</SapTag> {Cus:Sap,S=point P=points SapTag=0}.";
        assert_eq!(
            fmt.format(raw, &["300%".into(), "2".into()]),
            "**Basic Attack**\nPress to deal Havoc DMG equal to **300%** and gain **2** points."
        );
    }

    #[tokio::test]
    #[ignore] // network: cargo test -- --ignored --nocapture
    async fn live() {
        let http = Client::new();
        let base = "https://static.nanoka.cc";
        let idx = fetch_index(&http, base).await.unwrap();
        println!("WuWa {} -> {} chars, {} weapons", idx.version, idx.chars.len(), idx.weapons.len());
        assert!(idx.chars.len() > 40);
        assert!(idx.weapons.len() > 80);
        for q in ["changli", "jinhsi", "rover havoc", "散華", ""] {
            let r: Vec<_> = search(&idx.chars, q, 6)
                .iter()
                .map(|c| format!("{} [★{} {} {}]", c.name, c.rarity, c.element, c.weapon))
                .collect();
            println!("{q:?} -> {r:?}");
        }
        let raw_tag = Regex::new(r"</?[a-zA-Z_][^>]*>|\{Cus:|\{\d+\}").unwrap();
        for q in ["changli", "yangyang xuanling"] {
            let ch = search(&idx.chars, q, 1)[0];
            let v = fetch_view(&http, base, &idx.version, &ch.id, ch.jp_name.clone()).await.unwrap().unwrap();
            println!("=== {} ({:?}) | ★{} {} {} | {} ===", v.name, v.jp_name, v.rarity, v.element, v.weapon, v.title);
            assert!(v.skills.len() >= 6);
            for sk in &v.skills {
                assert!(!raw_tag.is_match(&sk.desc), "raw tag in {} {}: {}", v.name, sk.name, sk.desc);
                println!("  [{}] {} (len={})", sk.label, sk.name, sk.desc.chars().count());
            }
        }
        for q in ["emerald", "blazing brilliance", "lustrous razor", "blooming"] {
            let w = search(&idx.weapons, q, 1)[0];
            let v = fetch_weapon_view(&http, base, &idx.version, &w.id, w.jp_name.clone()).await.unwrap().unwrap();
            println!("=== WEAPON {} ({:?}) | ★{} {} | {} ===", v.name, v.jp_name, v.rarity, v.weapon_type, v.stats);
            println!("  [{}] {}", v.effect_name, v.effect_desc);
            assert!(!v.stats.is_empty());
            assert!(!raw_tag.is_match(&v.effect_desc), "raw tag in weapon {}: {}", v.name, v.effect_desc);
        }
    }
}
