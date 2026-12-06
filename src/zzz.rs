//! Zenless Zone Zero agent & W-Engine data from nanoka.cc (English text, icons, portraits, multi-lang search).
use crate::search::{normalize, words_of, Searchable};
use anyhow::{anyhow, Context, Result};
use regex::Regex;
use reqwest::Client;
use serde_json::Value;
use std::collections::HashMap;
use tracing::warn;

/// Agents, W-Engines (weapons) and the noun map used to fill in `<Term:id>` tags.
#[derive(Default)]
pub struct ZzzIndex {
    pub version: String,
    pub agents: Vec<AgentEntry>,
    pub wengines: Vec<WEngineEntry>,
    pub nouns: HashMap<String, String>,
}

/// One agent in autocomplete. `order` is the agent id.
pub struct AgentEntry {
    pub id: u64,
    pub name: String,
    pub jp_name: Option<String>,
    pub rank: &'static str,
    pub specialty: &'static str,
    pub element: &'static str,
    order: u64,
    haystack: String,
    words: Vec<String>,
    name_norm: String,
}

impl Searchable for AgentEntry {
    fn words(&self) -> &[String] { &self.words }
    fn haystack(&self) -> &str { &self.haystack }
    fn name_norm(&self) -> &str { &self.name_norm }
    fn order(&self) -> u64 { self.order }
}

/// One W-Engine in autocomplete. Higher rank sorts first, then by id.
pub struct WEngineEntry {
    pub id: u64,
    pub name: String,
    pub jp_name: Option<String>,
    pub rank: &'static str,
    pub specialty: &'static str,
    order: u64,
    haystack: String,
    words: Vec<String>,
    name_norm: String,
}

impl Searchable for WEngineEntry {
    fn words(&self) -> &[String] { &self.words }
    fn haystack(&self) -> &str { &self.haystack }
    fn name_norm(&self) -> &str { &self.name_norm }
    fn order(&self) -> u64 { self.order }
}

/// Everything the W-Engine embed shows. `talent_u5` is only set when the level-5 text differs
/// from level 1.
pub struct WEngineView {
    pub name: String,
    pub jp_name: Option<String>,
    pub url: String,
    pub rank: &'static str,
    pub specialty: String,
    pub stats: String,
    pub talent_name: String,
    pub talent_u1: String,
    pub talent_u5: Option<String>,
    pub lore: String,
    pub icon: Option<String>,
}

/// One skill block in the agent embed. `icon` is a full URL.
pub struct Skill {
    pub label: String,
    pub desc: String,
    pub icon: String,
}

/// Everything the agent embed shows. `element_id` is the numeric element code, and
/// `has_potential` is true when the agent has awakening data.
pub struct AgentView {
    pub name: String,
    pub jp_name: Option<String>,
    pub url: String,
    pub rank: &'static str,
    pub specialty: String,
    pub element: String,
    pub element_id: u64,
    pub hit_type: String,
    pub faction: String,
    pub has_potential: bool,
    pub thumb: Option<String>,
    pub portrait: Option<String>,
    pub skills: Vec<Skill>,
}

fn st(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

/// Rank code to letter (4 = S, 3 = A, 2 = B). Anything else becomes "?".
fn rank_label(rank: u64) -> &'static str {
    match rank {
        4 => "S",
        3 => "A",
        2 => "B",
        _ => "?",
    }
}

/// Specialty (combat role) code to name.
fn specialty_label(id: u64) -> &'static str {
    match id {
        1 => "Attack",
        2 => "Stun",
        3 => "Anomaly",
        4 => "Support",
        5 => "Defense",
        6 => "Rupture",
        7 => "Armorer",
        _ => "Unknown",
    }
}

/// Element code to name. The codes are 200-205 for the base elements and 300 for Lumiflux.
fn element_label(id: u64) -> &'static str {
    match id {
        200 => "Physical",
        201 => "Fire",
        202 => "Ice",
        203 => "Electric",
        204 => "Wind",
        205 => "Ether",
        300 => "Lumiflux",
        _ => "Unknown",
    }
}

/// The first string value of an object like `{"1": "Attack"}`. Returns "" when empty.
fn first_map_val(v: &Value) -> String {
    v.as_object()
        .and_then(|m| m.values().next())
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string()
}

/// The first key of an object like `{"200": "Physical"}`, read as a number. Returns 0 when it's missing.
fn first_map_key_u64(v: &Value) -> u64 {
    v.as_object()
        .and_then(|m| m.keys().next())
        .and_then(|k| k.parse::<u64>().ok())
        .unwrap_or(0)
}

/// Builds the agent list from the nanoka object (keyed by id). Entries without an English name are skipped.
fn parse_agents(v: &Value) -> Result<Vec<AgentEntry>> {
    let obj = v.as_object().context("zzz character list was not a JSON object")?;
    let mut out = Vec::with_capacity(obj.len());
    for (k, c) in obj {
        let Ok(id) = k.parse::<u64>() else { continue };
        let name = st(&c["en"]).to_string();
        if name.is_empty() {
            continue;
        }
        let code = st(&c["code"]);
        let ja = st(&c["ja"]);
        let zh = st(&c["zh"]);
        let ko = st(&c["ko"]);
        let rank = rank_label(c["rank"].as_u64().unwrap_or(0));
        let specialty = specialty_label(c["type"].as_u64().unwrap_or(0));
        let element = element_label(c["element"].as_u64().unwrap_or(0));
        let text = format!("{name} {code} {ja} {zh} {ko} {specialty} {element} {rank}-rank");
        out.push(AgentEntry {
            id,
            order: id,
            words: words_of(&text),
            haystack: normalize(&text),
            name_norm: normalize(&name),
            name,
            jp_name: if ja.is_empty() { None } else { Some(ja.to_string()) },
            rank,
            specialty,
            element,
        });
    }
    Ok(out)
}

/// Builds the W-Engine list. Same shape as the agent list. The sort key puts rank first.
fn parse_wengines(v: &Value) -> Result<Vec<WEngineEntry>> {
    let obj = v.as_object().context("zzz weapon list was not a JSON object")?;
    let mut out = Vec::with_capacity(obj.len());
    for (k, w) in obj {
        let Ok(id) = k.parse::<u64>() else { continue };
        let name = st(&w["en"]).to_string();
        if name.is_empty() {
            continue;
        }
        let ja = st(&w["ja"]);
        let zh = st(&w["zh"]);
        let ko = st(&w["ko"]);
        let rank_num = w["rank"].as_u64().unwrap_or(0);
        let rank = rank_label(rank_num);
        let specialty = specialty_label(w["type"].as_u64().unwrap_or(0));
        let sub = st(&w["sub"]);
        let order = rank_num * 100_000_000 + id;
        let text = format!("{name} {ja} {zh} {ko} {specialty} {sub} {rank}-rank");
        out.push(WEngineEntry {
            id,
            order,
            words: words_of(&text),
            haystack: normalize(&text),
            name_norm: normalize(&name),
            name,
            jp_name: if ja.is_empty() { None } else { Some(ja.to_string()) },
            rank,
            specialty,
        });
    }
    Ok(out)
}

/// Builds the noun id-to-name map, keeping only entries that have a name.
fn parse_nouns(v: &Value) -> HashMap<String, String> {
    v.as_object()
        .map(|m| {
            m.iter()
                .filter_map(|(k, val)| {
                    let name = val["name"].as_str().filter(|s| !s.is_empty())?;
                    Some((k.clone(), name.to_string()))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Looks up the current ZZZ data version, then downloads agents, W-Engines and nouns in parallel.
/// Agents are required. W-Engines and nouns are optional. Without nouns, `<Term>` tags fall back to their inner text.
pub async fn fetch_index(http: &Client, base: &str) -> Result<ZzzIndex> {
    let manifest: Value = http
        .get(format!("{base}/manifest.json"))
        .send().await?.error_for_status()?
        .json().await.context("nanoka manifest was not JSON")?;
    let zzz = &manifest["zzz"];
    let version = zzz["live"]
        .as_str()
        .or_else(|| zzz["latest"].as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("no zzz version in nanoka manifest"))?
        .to_string();

    let chars_fut = async {
        http.get(format!("{base}/zzz/{version}/character.json"))
            .send().await?.error_for_status()?
            .json::<Value>().await.context("zzz character list was not JSON")
    };
    let weps_fut = async {
        http.get(format!("{base}/zzz/{version}/weapon.json"))
            .send().await?.error_for_status()?
            .json::<Value>().await.context("zzz weapon list was not JSON")
    };
    let nouns_fut = async {
        http.get(format!("{base}/zzz/{version}/en/noun.json"))
            .send().await?.error_for_status()?
            .json::<Value>().await.context("zzz noun map was not JSON")
    };

    let (chars_res, weps_res, nouns_res) = tokio::join!(chars_fut, weps_fut, nouns_fut);
    let agents = parse_agents(&chars_res?)?;
    let wengines = match weps_res.and_then(|v| parse_wengines(&v)) {
        Ok(w) => w,
        Err(e) => {
            warn!("zzz weapon list load failed: {e:#}");
            Vec::new()
        }
    };
    let nouns = match nouns_res {
        Ok(v) => parse_nouns(&v),
        Err(e) => {
            warn!("zzz noun map fetch failed (continuing without term names): {e:#}");
            HashMap::new()
        }
    };
    Ok(ZzzIndex { version, agents, wengines, nouns })
}

/// Turns ZZZ's markup into Discord text. Terms become bold, icon tags become labels like
/// `[Dodge]`, green highlights become bold, and remaining tags are removed.
struct Cleaner {
    term_re: Regex,
    icon_re: Regex,
    green_re: Regex,
    tag_re: Regex,
}

impl Cleaner {
    fn new() -> Self {
        Self {
            term_re: Regex::new(r"<Term:(\d+)>(.*?)</Term>").unwrap(),
            icon_re: Regex::new(r"<IconMap:([^>]+)>").unwrap(),
            green_re: Regex::new(r"<color=#2BAD00>(.*?)</color>").unwrap(),
            tag_re: Regex::new(r"</?[a-zA-Z_][^>]*>").unwrap(),
        }
    }

    /// Cleans one piece of text. `<Term:id>` uses its inner text when there is some, otherwise the
    /// noun map's name for that id.
    fn clean(&self, raw: &str, nouns: &HashMap<String, String>) -> String {
        let s = self.term_re.replace_all(raw, |caps: &regex::Captures| {
            let inner = caps[2].trim();
            if !inner.is_empty() {
                format!("**{inner}**")
            } else if let Some(name) = nouns.get(&caps[1]) {
                format!("**{name}**")
            } else {
                String::new()
            }
        });
        // Icon names map to in-game button names. Unknown icons are removed.
        let s = self.icon_re.replace_all(&s, |caps: &regex::Captures| {
            let k = &caps[1];
            if k == "Icon_Normal" {
                "[Basic Attack]"
            } else if k == "Icon_Evade" {
                "[Dodge]"
            } else if k == "Icon_Special" {
                "[Special Attack]"
            } else if k.starts_with("Icon_SpecialReady") {
                "[EX Special]"
            } else if k.starts_with("Icon_UltimateReady") || k.starts_with("Icon_Ult") {
                "[Ultimate]"
            } else if k == "Icon_Switch" {
                "[Assist]"
            } else {
                ""
            }
        });
        let s = self.green_re.replace_all(&s, "**$1**");
        let s = self.tag_re.replace_all(&s, "");
        s.trim().to_string()
    }
}

/// Whether a skill variant applies to the chosen awakening. Items with no potential list always
/// apply. With a max potential, the item must list it. Without one, it must list 0 (base).
fn matches_potential(item: &Value, max_pot: Option<u64>) -> bool {
    let Some(arr) = item["potential"].as_array() else {
        return true;
    };
    if arr.is_empty() {
        return true;
    }
    match max_pot {
        Some(p) => arr.iter().any(|x| x.as_u64() == Some(p)),
        None => arr.iter().any(|x| x.as_u64() == Some(0)),
    }
}

/// Builds the agent embed. Takes the Core Skill and the five combat skills, using the awakening
/// variant when the agent has one.
fn parse_view(base: &str, id: u64, c: &Value, jp_name: Option<String>, nouns: &HashMap<String, String>) -> AgentView {
    let cleaner = Cleaner::new();
    // The highest awakening (potential) id. None when the agent has no awakening.
    let max_pot = c["potential"]
        .as_array()
        .and_then(|a| a.iter().filter_map(|x| x.as_u64()).max());

    // Prefer the full in-game name, otherwise the short one.
    let full_name = st(&c["partner_info"]["full_name"]);
    let short_name = st(&c["name"]);
    let name = if !full_name.is_empty() { full_name } else { short_name }.to_string();

    let rank = rank_label(c["rarity"].as_u64().unwrap_or(0));
    let specialty = first_map_val(&c["weapon_type"]);
    let element_id = first_map_key_u64(&c["element_type"]);
    let base_elem = first_map_val(&c["element_type"]);
    // A special element (e.g. Frost on an Ice agent) is shown as "Special (Base)".
    let spec_elem = st(&c["special_element_type"]["name"]);
    let element = if !spec_elem.is_empty() && spec_elem != base_elem {
        format!("{spec_elem} ({base_elem})")
    } else {
        base_elem
    };
    let hit_type = first_map_val(&c["hit_type"]);
    let faction = first_map_val(&c["camp"]);

    // Portrait comes from the `icon` asset. The thumbnail is the file name from the partner icon path.
    let icon = st(&c["icon"]);
    let portrait = if icon.is_empty() {
        None
    } else {
        Some(format!("{base}/assets/zzz/{icon}.webp"))
    };
    let thumb = st(&c["partner_info"]["icon_path"])
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .map(|f| f.trim_end_matches(".png"))
        .map(|stem| format!("{base}/assets/zzz/{stem}.webp"));

    let mut skills = Vec::new();

    // 1. Core Skill: the highest level, using the awakened variant when there is one.
    // Each core description gets the name from the same position in `name`.
    if let Some(levels) = c["passive"]["level"].as_object() {
        let best = levels
            .values()
            .filter(|l| matches_potential(l, max_pot))
            .max_by_key(|l| l["level"].as_u64().unwrap_or(0));
        if let Some(p) = best {
            let names = p["name"].as_array().map(|a| a.as_slice()).unwrap_or(&[]);
            let descs = p["desc"].as_array().map(|a| a.as_slice()).unwrap_or(&[]);
            let mut parts = Vec::new();
            for (i, d) in descs.iter().enumerate() {
                let body = cleaner.clean(st(d), nouns);
                if body.is_empty() {
                    continue;
                }
                let heading = names.get(i).map(st).unwrap_or("");
                if heading.is_empty() {
                    parts.push(body);
                } else {
                    parts.push(format!("**{heading}**\n{body}"));
                }
            }
            if !parts.is_empty() {
                skills.push(Skill {
                    label: "Core Skill".into(),
                    desc: parts.join("\n\n"),
                    icon: format!("{base}/assets/zzz/Icon_CoreSkill.webp"),
                });
            }
        }
    }

    // 2. Five combat skills in in-game order. Each entry in the group is one variant, filtered by awakening.
    const GROUPS: [(&str, &str, &str); 5] = [
        ("basic", "Basic Attack", "Icon_Normal.webp"),
        ("dodge", "Dodge", "Icon_Evade.webp"),
        ("special", "Special Attack", "Icon_SpecialReady.webp"),
        ("chain", "Chain Attack & Ultimate", "Icon_UltimateReady.webp"),
        ("assist", "Assist", "Icon_Switch.webp"),
    ];
    for (key, label, icon_file) in GROUPS {
        let Some(descs) = c["skill"][key]["description"].as_array() else { continue };
        let mut parts = Vec::new();
        for item in descs {
            if !matches_potential(item, max_pot) {
                continue;
            }
            let raw = st(&item["desc"]);
            if raw.is_empty() {
                continue;
            }
            let body = cleaner.clean(raw, nouns);
            if body.is_empty() {
                continue;
            }
            let title = st(&item["name"]);
            if title.is_empty() {
                parts.push(body);
            } else {
                parts.push(format!("**{title}**\n{body}"));
            }
        }
        if !parts.is_empty() {
            skills.push(Skill {
                label: label.into(),
                desc: parts.join("\n\n"),
                icon: format!("{base}/assets/zzz/{icon_file}"),
            });
        }
    }

    AgentView {
        name,
        jp_name,
        url: format!("https://zzz.nanoka.cc/character/{id}"),
        rank,
        specialty,
        element,
        element_id,
        hit_type,
        faction,
        has_potential: max_pot.is_some(),
        thumb,
        portrait,
        skills,
    }
}

/// Fetches an agent's detail JSON and builds the embed. Returns None on 404.
pub async fn fetch_view(
    http: &Client,
    base: &str,
    version: &str,
    id: u64,
    jp_name: Option<String>,
    nouns: &HashMap<String, String>,
) -> Result<Option<AgentView>> {
    let r = http
        .get(format!("{base}/zzz/{version}/en/character/{id}.json"))
        .send()
        .await?;
    if r.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let c: Value = r.error_for_status()?.json().await.context("zzz agent detail was not JSON")?;
    Ok(Some(parse_view(base, id, &c, jp_name, nouns)))
}

/// W-Engine stat line at level 60. Base ATK is scaled by the level and star rates from the data
/// (rates are in 1/10000). The substat is shown after it when present.
fn format_wengine_stats(w: &Value) -> String {
    let Some(bp) = w["base_property"]["value"].as_f64() else {
        return String::new();
    };
    let bp_name = match st(&w["base_property"]["name"]) {
        "" => "Base ATK",
        s => s,
    };
    let (max_lv, l_rate) = w["level"]
        .as_object()
        .and_then(|m| {
            m.get("60")
                .map(|v| (60u32, v["rate"].as_f64().unwrap_or(0.0)))
                .or_else(|| {
                    m.iter()
                        .filter_map(|(k, v)| Some((k.parse::<u32>().ok()?, v["rate"].as_f64().unwrap_or(0.0))))
                        .max_by_key(|(lv, _)| *lv)
                })
        })
        .unwrap_or((60, 0.0));
    let (star_rate, rand_rate) = w["stars"]
        .as_object()
        .and_then(|m| {
            m.get("5").or_else(|| {
                m.iter()
                    .filter_map(|(k, v)| Some((k.parse::<u32>().ok()?, v)))
                    .max_by_key(|(k, _)| *k)
                    .map(|(_, v)| v)
            })
        })
        .map(|s| {
            (
                s["star_rate"].as_f64().unwrap_or(0.0),
                s["rand_rate"].as_f64().unwrap_or(0.0),
            )
        })
        .unwrap_or((0.0, 0.0));
    let atk = (bp * (1.0 + l_rate / 10000.0 + star_rate / 10000.0)).round() as i64;

    let sub_part = w["rand_property"]["value"].as_f64().map(|rp| {
        let name = match st(&w["rand_property"]["name"]) {
            "" => "Substat",
            s => s,
        };
        let raw = rp * (1.0 + rand_rate / 10000.0);
        if st(&w["rand_property"]["format"]).contains('%') {
            format!("**{name} {:.1}%**", raw / 100.0)
        } else {
            format!("**{name} {}**", raw.round() as i64)
        }
    });

    match sub_part {
        Some(sub) => format!("Lv.{max_lv}: **{bp_name} {atk}** · {sub}"),
        None => format!("Lv.{max_lv}: **{bp_name} {atk}**"),
    }
}

/// Builds the W-Engine embed: stats, the talent at levels 1 and 5, and lore.
fn parse_wengine_view(
    base: &str,
    id: u64,
    w: &Value,
    jp_name: Option<String>,
    nouns: &HashMap<String, String>,
) -> WEngineView {
    let cleaner = Cleaner::new();
    let name = st(&w["name"]).to_string();
    let rank = rank_label(w["rarity"].as_u64().unwrap_or(0));
    let specialty = first_map_val(&w["weapon_type"]);
    let stats = format_wengine_stats(w);

    let t1 = &w["talents"]["1"];
    let t5 = &w["talents"]["5"];
    let talent_name = st(&t1["name"]).to_string();
    let talent_u1 = cleaner.clean(st(&t1["desc"]), nouns);
    let u5_clean = cleaner.clean(st(&t5["desc"]), nouns);
    let talent_u5 = if !u5_clean.is_empty() && u5_clean != talent_u1 {
        Some(u5_clean)
    } else {
        None
    };

    let lore = cleaner.clean(st(&w["desc"]), nouns);
    let icon = st(&w["icon"])
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .map(|f| f.trim_end_matches(".png").trim_end_matches(".webp"))
        .map(|stem| format!("{base}/assets/zzz/{stem}.webp"));

    WEngineView {
        name,
        jp_name,
        url: format!("https://zzz.nanoka.cc/weapon/{id}"),
        rank,
        specialty,
        stats,
        talent_name,
        talent_u1,
        talent_u5,
        lore,
        icon,
    }
}

/// Fetches a W-Engine's detail JSON and builds the embed. Returns None on 404.
pub async fn fetch_wengine_view(
    http: &Client,
    base: &str,
    version: &str,
    id: u64,
    jp_name: Option<String>,
    nouns: &HashMap<String, String>,
) -> Result<Option<WEngineView>> {
    let r = http
        .get(format!("{base}/zzz/{version}/en/weapon/{id}.json"))
        .send()
        .await?;
    if r.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let w: Value = r.error_for_status()?.json().await.context("zzz weapon detail was not JSON")?;
    Ok(Some(parse_wengine_view(base, id, &w, jp_name, nouns)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::search;
    use serde_json::json;

    #[test]
    fn cleans_zzz_markup_and_terms() {
        let cleaner = Cleaner::new();
        let mut nouns = HashMap::new();
        nouns.insert("1000051".into(), "Encore".into());
        let raw = "Press <IconMap:Icon_SpecialReady> to consume <Term:1000051></Term> and deal <color=#98EFF0>Frost DMG</color> equal to <color=#2BAD00>1,500%</color> ATK.";
        assert_eq!(
            cleaner.clean(raw, &nouns),
            "Press [EX Special] to consume **Encore** and deal Frost DMG equal to **1,500%** ATK."
        );
    }

    #[test]
    fn filters_awakened_potential_without_duplicates() {
        let c = json!({
            "name": "Nekomata",
            "rarity": 4,
            "icon": "IconRole11",
            "weapon_type": {"1": "Attack"},
            "element_type": {"200": "Physical"},
            "hit_type": {"101": "Slash"},
            "camp": {"1": "Cunning Hares"},
            "potential": [102100, 102105],
            "partner_info": {
                "full_name": "Nekomiya Mana",
                "icon_path": "UI/Sprite/A1DynamicLoad/IconRoleCircle/UnPacker/IconRoleCircle11.png"
            },
            "passive": {
                "level": {
                    "1": {"level": 7, "potential": [0], "name": ["Core"], "desc": ["Old core"]},
                    "2": {"level": 7, "potential": [102100, 102105], "name": ["Core"], "desc": ["Buffed core"]}
                }
            },
            "skill": {
                "basic": {
                    "description": [
                        {"name": "Slash", "desc": "Old slash", "potential": [0]},
                        {"name": "Slash", "desc": "New slash", "potential": [102100, 102105]},
                        {"name": "Slash", "param": {}, "potential": [102100, 102105]}
                    ]
                }
            }
        });
        let v = parse_view("https://static.nanoka.cc", 1021, &c, Some("猫宮又奈".into()), &HashMap::new());
        assert_eq!(v.name, "Nekomiya Mana");
        assert!(v.has_potential);
        assert_eq!(v.skills.len(), 2);
        assert!(v.skills[0].desc.contains("Buffed core"));
        assert!(!v.skills[0].desc.contains("Old core"));
        assert!(v.skills[1].desc.contains("New slash"));
        assert!(!v.skills[1].desc.contains("Old slash"));
    }

    #[tokio::test]
    #[ignore] // network: cargo test -- --ignored --nocapture
    async fn live() {
        let http = Client::new();
        let base = "https://static.nanoka.cc";
        let idx = fetch_index(&http, base).await.unwrap();
        println!("ZZZ {} -> {} agents, {} w-engines, {} nouns", idx.version, idx.agents.len(), idx.wengines.len(), idx.nouns.len());
        assert!(idx.agents.len() > 40);
        assert!(idx.wengines.len() > 50);
        for q in ["anby", "miyabi", "星見", "billy", "anomaly", ""] {
            let r: Vec<_> = search(&idx.agents, q, 6)
                .iter()
                .map(|a| format!("{} [{}-Rank {} {}]", a.name, a.rank, a.specialty, a.element))
                .collect();
            println!("{q:?} -> {r:?}");
        }
        let raw_tag = Regex::new(r"</?[a-zA-Z_][^>]*>").unwrap();
        for id in [1091_u64, 1021, 1661] {
            let jp = idx.agents.iter().find(|a| a.id == id).and_then(|a| a.jp_name.clone());
            let v = fetch_view(&http, base, &idx.version, id, jp, &idx.nouns).await.unwrap().unwrap();
            println!("=== {} ({:?}) | {}-Rank {} {} | {} ===", v.name, v.jp_name, v.rank, v.specialty, v.element, v.faction);
            assert_eq!(v.skills.len(), 6);
            for sk in &v.skills {
                assert!(!raw_tag.is_match(&sk.desc), "raw tag in {} {}: {}", v.name, sk.label, sk.desc);
                println!("  [{}] len={}", sk.label, sk.desc.chars().count());
            }
        }
        let w = search(&idx.wengines, "hailstorm", 1)[0];
        let wv = fetch_wengine_view(&http, base, &idx.version, w.id, w.jp_name.clone(), &idx.nouns).await.unwrap().unwrap();
        println!("=== W-ENGINE {} | {}-Rank {} | {} ===", wv.name, wv.rank, wv.specialty, wv.stats);
        assert!(!wv.stats.is_empty());
        assert!(!wv.talent_u1.is_empty());
        assert!(!raw_tag.is_match(&wv.talent_u1), "raw tag in {}: {}", wv.name, wv.talent_u1);
    }
}
