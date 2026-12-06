//! Genshin Impact character & weapon data from nanoka.cc (English text, portraits, icons, multi-lang search).
use crate::search::{normalize, words_of, Searchable};
use anyhow::{anyhow, Context, Result};
use regex::Regex;
use reqwest::Client;
use serde_json::Value;
use tracing::warn;

/// Characters and weapons, plus the data `version` they came from (used in the detail URLs).
#[derive(Default)]
pub struct GenshinIndex {
    pub version: String,
    pub chars: Vec<GenshinEntry>,
    pub weapons: Vec<GenshinWeaponEntry>,
}

/// One character in autocomplete. `order` is the release date, so newer characters rank first.
pub struct GenshinEntry {
    pub id: String,
    pub name: String,
    pub jp_name: Option<String>,
    pub rarity: u8,
    pub element: String,
    pub weapon: &'static str,
    order: u64,
    haystack: String,
    words: Vec<String>,
    name_norm: String,
}

impl Searchable for GenshinEntry {
    fn words(&self) -> &[String] { &self.words }
    fn haystack(&self) -> &str { &self.haystack }
    fn name_norm(&self) -> &str { &self.name_norm }
    fn order(&self) -> u64 { self.order }
}

/// One weapon in autocomplete. Skins are excluded when the list is built.
pub struct GenshinWeaponEntry {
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

impl Searchable for GenshinWeaponEntry {
    fn words(&self) -> &[String] { &self.words }
    fn haystack(&self) -> &str { &self.haystack }
    fn name_norm(&self) -> &str { &self.name_norm }
    fn order(&self) -> u64 { self.order }
}

/// Everything the weapon embed shows.
pub struct GenshinWeaponView {
    pub name: String,
    pub jp_name: Option<String>,
    pub url: String,
    pub rarity: u8,
    pub weapon_type: &'static str,
    pub stats: String,
    pub passive_name: String,
    pub passive_desc: String,
    pub lore: String,
    pub icon: Option<String>,
}

/// One character skill, talent group, or passive group, ready for the embed.
pub struct Skill {
    pub label: String,
    pub name: String,
    pub desc: String,
    pub icon: Option<String>,
    pub meta: String,
}

/// Everything the character embed shows.
pub struct GenshinView {
    pub name: String,
    pub jp_name: Option<String>,
    pub url: String,
    pub rarity: u8,
    pub element: String,
    pub weapon: &'static str,
    pub title: String,
    pub affiliation: String,
    pub constellation: String,
    pub thumb: Option<String>,
    pub portrait: Option<String>,
    pub skills: Vec<Skill>,
}

fn st(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

/// Star rating from the rank code. Five-star codes are ORANGE; everything else we list is 4★.
fn rarity_num(s: &str) -> u8 {
    match s {
        "QUALITY_ORANGE" | "QUALITY_ORANGE_SP" => 5,
        "QUALITY_PURPLE" => 4,
        _ => 4,
    }
}

/// Maps the game's weapon-type code to the name players use.
fn weapon_label(s: &str) -> &'static str {
    match s {
        "WEAPON_SWORD_ONE_HAND" => "Sword",
        "WEAPON_CLAYMORE" => "Claymore",
        "WEAPON_POLE" => "Polearm",
        "WEAPON_CATALYST" => "Catalyst",
        "WEAPON_BOW" => "Bow",
        "WEAPON_CROSSBOW" => "Crossbow",
        _ => "Weapon",
    }
}

/// Takes the date part of a release string ("2021-03-02...") and turns it into 20210302.
fn date_order(s: &str) -> u64 {
    s.get(..10)
        .unwrap_or(s)
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect::<String>()
        .parse()
        .unwrap_or(0)
}

/// The Traveler has one id per element, and Aether and Lumine are the two twins. This gives
/// each Traveler a name that says which one it is, plus the twin's name for search.
fn display_name(id: &str, raw_name: &str, element: &str) -> (String, &'static str) {
    if raw_name == "Traveler" || id.starts_with("10000005") || id.starts_with("10000007") {
        let (twin, extra) = if id.starts_with("10000005") {
            ("Aether", "Aether 空")
        } else if id.starts_with("10000007") {
            ("Lumine", "Lumine 蛍")
        } else {
            ("", "")
        };
        let label = match (twin.is_empty(), element.is_empty() || element == "None") {
            (false, false) => format!("Traveler ({twin} · {element})"),
            (false, true) => format!("Traveler ({twin})"),
            (true, false) => format!("Traveler ({element})"),
            (true, true) => "Traveler".to_string(),
        };
        (label, extra)
    } else {
        (raw_name.to_string(), "")
    }
}

/// Builds the character list from the nanoka object (keyed by id).
fn parse_chars(v: &Value) -> Result<Vec<GenshinEntry>> {
    let obj = v.as_object().context("genshin character list was not a JSON object")?;
    let mut out = Vec::with_capacity(obj.len());
    for (id, c) in obj {
        let raw_en = st(&c["en"]);
        if raw_en.is_empty() {
            continue;
        }
        // A "Traveler" with no element is a placeholder entry, so skip it.
        let element = st(&c["element"]).to_string();
        if element == "None" && raw_en == "Traveler" {
            continue;
        }
        let (name, extra_twin) = display_name(id, raw_en, &element);
        let ja = st(&c["ja"]);
        let zh = st(&c["zh"]);
        let ko = st(&c["ko"]);
        let rarity = rarity_num(st(&c["rank"]));
        let weapon = weapon_label(st(&c["weapon"]));
        let text = format!("{name} {extra_twin} {ja} {zh} {ko} {element} {weapon} {rarity}star");
        let order = date_order(st(&c["release"]));
        out.push(GenshinEntry {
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

/// Builds the weapon list. Skins are dropped. The sort key is rarity, then the weapon id.
fn parse_weapons(v: &Value) -> Result<Vec<GenshinWeaponEntry>> {
    let obj = v.as_object().context("genshin weapon list was not a JSON object")?;
    let mut out = Vec::with_capacity(obj.len());
    for (id, w) in obj {
        if w["skin"].as_bool().unwrap_or(false) {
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
        let weapon_type = weapon_label(st(&w["type"]));
        let order = (rarity as u64) * 100_000_000 + id.parse::<u64>().unwrap_or(0);
        let text = format!("{name} {ja} {zh} {ko} {weapon_type} {rarity}star");
        out.push(GenshinWeaponEntry {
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

/// Looks up the current Genshin data version in nanoka's manifest, then downloads the
/// character and weapon lists for that version. Characters are required, weapons are optional.
pub async fn fetch_index(http: &Client, base: &str) -> Result<GenshinIndex> {
    let manifest: Value = http
        .get(format!("{base}/manifest.json"))
        .send().await?.error_for_status()?
        .json().await.context("nanoka manifest was not JSON")?;
    let gi = &manifest["gi"];
    let version = gi["live"]
        .as_str()
        .or_else(|| gi["latest"].as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("no gi version in nanoka manifest"))?
        .to_string();

    let chars_fut = async {
        http.get(format!("{base}/gi/{version}/character.json"))
            .send().await?.error_for_status()?
            .json::<Value>().await.context("genshin character list was not JSON")
    };
    let weps_fut = async {
        http.get(format!("{base}/gi/{version}/weapon.json"))
            .send().await?.error_for_status()?
            .json::<Value>().await.context("genshin weapon list was not JSON")
    };
    let (chars_res, weps_res) = tokio::join!(chars_fut, weps_fut);
    let chars = parse_chars(&chars_res?)?;
    let weapons = match weps_res.and_then(|v| parse_weapons(&v)) {
        Ok(w) => w,
        Err(e) => {
            warn!("genshin weapon list load failed: {e:#}");
            Vec::new()
        }
    };
    Ok(GenshinIndex { version, chars, weapons })
}

/// Strips Genshin's text markup. `{LINK#...}` markers are removed, gold-coloured spans
/// become bold, and any other tags are dropped.
struct Cleaner {
    gold_re: Regex,
    link_re: Regex,
    tag_re: Regex,
}

impl Cleaner {
    fn new() -> Self {
        Self {
            gold_re: Regex::new(r"<color=#FFD780(?:FF)?>([^<]+)</color>").unwrap(),
            link_re: Regex::new(r"\{/?LINK(?:#[^}]*)?\}").unwrap(),
            tag_re: Regex::new(r"</?[a-zA-Z_][^>]*>").unwrap(),
        }
    }

    fn clean(&self, raw: &str) -> String {
        let s = raw.replace("\\n", "\n");
        let s = self.link_re.replace_all(&s, "");
        let s = self.gold_re.replace_all(&s, "**$1**");
        let s = self.tag_re.replace_all(&s, "");
        s.trim().to_string()
    }
}

/// The "promote" block holds the skill's numbers at each upgrade level. Level 9 is the max,
/// so we use it if present, and otherwise the highest level there is.
fn promote_entry(skill: &Value) -> Option<&Value> {
    let promote = skill["promote"].as_object()?;
    promote.get("9").or_else(|| {
        promote
            .iter()
            .filter_map(|(k, v)| Some((k.parse::<u32>().ok()?, v)))
            .max_by_key(|(k, _)| *k)
            .map(|(_, v)| v)
    })
}

/// Builds the small meta line under a skill (cooldown, energy cost, duration), using the
/// max-level numbers. At most three notes are shown.
fn format_promote_meta(skill: &Value) -> String {
    let Some(p) = promote_entry(skill) else { return String::new() };
    let descs = p["desc"].as_array().map(|a| a.as_slice()).unwrap_or(&[]);
    let params = p["param"].as_array().or_else(|| p["params"].as_array()).map(|a| a.as_slice()).unwrap_or(&[]);
    let param_re = Regex::new(r"\{param(\d+):([^}]+)\}").unwrap();
    let mut notes = Vec::new();
    for d in descs {
        let Some(line) = d.as_str() else { continue };
        let Some((label, tpl)) = line.split_once('|') else { continue };
        let l = label.to_lowercase();
        if l.contains("cd") || l.contains("energy cost") || l.contains("duration") {
            let val = param_re.replace_all(tpl, |caps: &regex::Captures| {
                let idx = caps[1].parse::<usize>().ok().and_then(|n| n.checked_sub(1));
                let Some(num) = idx.and_then(|i| params.get(i)).and_then(|x| x.as_f64()) else {
                    return caps[0].to_string();
                };
                match &caps[2] {
                    "I" => format!("{}", num.round() as i64),
                    "F1" => format!("{num:.1}"),
                    "F1P" => format!("{:.1}%", num * 100.0),
                    "F2P" => format!("{:.2}%", num * 100.0),
                    "P" => format!("{}%", (num * 100.0).round() as i64),
                    _ => format!("{num:.1}"),
                }
            });
            notes.push(format!("{label}: {val}"));
            if notes.len() >= 3 {
                break;
            }
        }
    }
    notes.join(" · ")
}

/// Turns one character's detail JSON into the embed view: portrait and icon URLs, skills, and passives.
fn parse_view(base: &str, id: &str, c: &Value, jp_name: Option<String>) -> GenshinView {
    let cleaner = Cleaner::new();
    let element = st(&c["element"]).to_string();
    let (name, _) = display_name(id, st(&c["name"]), &element);
    let rarity = rarity_num(st(&c["rarity"]));
    let weapon = weapon_label(st(&c["weapon"]));
    let info = &c["chara_info"];
    let title = st(&info["title"]).to_string();
    let affiliation = st(&info["native"]).to_string();
    let constellation = st(&info["constellation"]).to_string();

    // The portrait file name is derived from the icon name ("UI_AvatarIcon_X" -> "UI_Gacha_AvatarImg_X").
    // The Travelers have no portrait file under that name, so we skip them.
    let icon_name = st(&c["icon"]);
    let thumb = if icon_name.is_empty() {
        None
    } else {
        Some(format!("{base}/assets/gi/{icon_name}.webp"))
    };
    let stem = icon_name.strip_prefix("UI_AvatarIcon_").unwrap_or("");
    let is_traveler = stem == "PlayerBoy" || stem == "PlayerGirl";
    let portrait = if !stem.is_empty() && !is_traveler {
        Some(format!("{base}/assets/gi/UI_Gacha_AvatarImg_{stem}.webp"))
    } else {
        None
    };

    let mut skills = Vec::new();
    if let Some(arr) = c["skills"].as_array() {
        for (i, s) in arr.iter().enumerate() {
            let sname = st(&s["name"]).to_string();
            let sdesc = cleaner.clean(st(&s["desc"]));
            if sname.is_empty() || sdesc.is_empty() {
                continue;
            }
            // Skills are in a fixed order: normal attack, elemental skill, burst, then extras.
            let label = match i {
                0 => "Normal Attack",
                1 => "Elemental Skill",
                2 => "Elemental Burst",
                _ => "Special Talent",
            };
            let icon = s["icon"]
                .as_str()
                .filter(|x| !x.is_empty())
                .or_else(|| promote_entry(s).and_then(|p| p["icon"].as_str()).filter(|x| !x.is_empty()))
                .map(|x| format!("{base}/assets/gi/{x}.webp"));
            skills.push(Skill {
                label: label.into(),
                name: sname,
                desc: sdesc,
                icon,
                meta: format_promote_meta(s),
            });
        }
    }

    // Group passives into a single clean embed to keep total embeds compact.
    if let Some(passives) = c["passives"].as_array() {
        let mut parts = Vec::new();
        let mut first_icon = None;
        for p in passives {
            let pname = st(&p["name"]);
            let pdesc = cleaner.clean(st(&p["desc"]));
            if pname.is_empty() || pdesc.is_empty() {
                continue;
            }
            if first_icon.is_none() {
                first_icon = p["icon"]
                    .as_str()
                    .filter(|x| !x.is_empty())
                    .map(|x| format!("{base}/assets/gi/{x}.webp"));
            }
            let tag = match p["unlock"].as_u64() {
                Some(1) => " (A1)",
                Some(4) => " (A4)",
                _ => "",
            };
            parts.push(format!("**{pname}{tag}**\n{pdesc}"));
        }
        if !parts.is_empty() {
            skills.push(Skill {
                label: "Passives".into(),
                name: "Passive Talents".into(),
                desc: parts.join("\n\n"),
                icon: first_icon,
                meta: String::new(),
            });
        }
    }

    GenshinView {
        name,
        jp_name,
        url: format!("https://gi.nanoka.cc/character/{id}"),
        rarity,
        element,
        weapon,
        title,
        affiliation,
        constellation,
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
) -> Result<Option<GenshinView>> {
    let r = http
        .get(format!("{base}/gi/{version}/en/character/{id}.json"))
        .send()
        .await?;
    if r.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let c: Value = r.error_for_status()?.json().await.context("genshin detail was not JSON")?;
    Ok(Some(parse_view(base, id, &c, jp_name)))
}

/// Maps a substat key (e.g. "fight_prop_critical") to its label. The bool says whether
/// the value is a percentage.
fn stat_prop_label(key: &str) -> (&'static str, bool) {
    match key {
        "fight_prop_critical" => ("CRIT Rate", true),
        "fight_prop_critical_hurt" => ("CRIT DMG", true),
        "fight_prop_attack_percent" => ("ATK", true),
        "fight_prop_hp_percent" => ("HP", true),
        "fight_prop_defense_percent" => ("DEF", true),
        "fight_prop_charge_efficiency" => ("Energy Recharge", true),
        "fight_prop_element_mastery" => ("Elemental Mastery", false),
        "fight_prop_physical_add_hurt" => ("Physical DMG Bonus", true),
        _ => ("Substat", true),
    }
}

/// Weapon stat line at max level: base ATK (with ascension bonus) plus one substat.
/// `stats_modifier` has a multiplier per level, so we multiply the base by the max-level value.
fn format_weapon_stats(w: &Value) -> String {
    let Some(sm) = w["stats_modifier"].as_object() else {
        return String::new();
    };
    let Some(atk_obj) = sm.get("atk") else {
        return String::new();
    };
    let Some(atk_base) = atk_obj["base"].as_f64() else {
        return String::new();
    };
    let Some(levels) = atk_obj["levels"].as_object() else {
        return String::new();
    };
    let Some((max_lv, atk_mult)) = levels
        .get("90")
        .and_then(|v| v.as_f64())
        .map(|m| (90u32, m))
        .or_else(|| {
            levels
                .iter()
                .filter_map(|(k, v)| Some((k.parse::<u32>().ok()?, v.as_f64()?)))
                .max_by_key(|(lv, _)| *lv)
        })
    else {
        return String::new();
    };
    let asc_bonus = w["ascension"]
        .as_object()
        .and_then(|m| {
            m.get("6").or_else(|| {
                m.iter()
                    .filter_map(|(k, v)| Some((k.parse::<u32>().ok()?, v)))
                    .max_by_key(|(k, _)| *k)
                    .map(|(_, v)| v)
            })
        })
        .and_then(|a| a["fight_prop_base_attack"].as_f64())
        .unwrap_or(0.0);
    let atk = (atk_base * atk_mult + asc_bonus).round() as i64;

    // The first non-ATK entry is the substat. Show it at max level, the same way as ATK.
    let lv_key = max_lv.to_string();
    let sub_part = sm.iter().find(|(k, _)| k.as_str() != "atk").and_then(|(k, v)| {
        let base = v["base"].as_f64()?;
        let mult = v["levels"]
            .as_object()
            .and_then(|m| {
                m.get(&lv_key).and_then(|x| x.as_f64()).or_else(|| {
                    m.iter()
                        .filter_map(|(lk, lv)| Some((lk.parse::<u32>().ok()?, lv.as_f64()?)))
                        .max_by_key(|(lv, _)| *lv)
                        .map(|(_, m)| m)
                })
            })
            .unwrap_or(1.0);
        let raw = base * mult;
        let (label, is_pct) = stat_prop_label(k);
        if is_pct {
            Some(format!("**{label} {:.1}%**", raw * 100.0))
        } else {
            Some(format!("**{label} {}**", raw.round() as i64))
        }
    });

    match sub_part {
        Some(sub) => format!("Lv.{max_lv}: **Base ATK {atk}** · {sub}"),
        None => format!("Lv.{max_lv}: **Base ATK {atk}**"),
    }
}

/// Turns one weapon's detail JSON into the embed view. Shows R1 by default, and R1 and R5
/// together when they differ.
fn parse_weapon_view(base: &str, id: &str, w: &Value, jp_name: Option<String>) -> GenshinWeaponView {
    let cleaner = Cleaner::new();
    let name = st(&w["name"]).to_string();
    let rarity = w["rarity"].as_u64().or_else(|| w["rank"].as_u64()).unwrap_or(4) as u8;
    let weapon_type = weapon_label(
        w["weapon_type"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| st(&w["type"])),
    );
    let stats = format_weapon_stats(w);

    let r1 = &w["refinement"]["1"];
    let r5 = &w["refinement"]["5"];
    let passive_name = st(&r1["name"]).to_string();
    let r1_desc = cleaner.clean(st(&r1["desc"]));
    let r5_desc = cleaner.clean(st(&r5["desc"]));
    let passive_desc = if !r5_desc.is_empty() && r5_desc != r1_desc {
        format!("**R1:** {r1_desc}\n\n**R5:** {r5_desc}")
    } else {
        r1_desc
    };

    let lore = cleaner.clean(st(&w["desc"]));
    let icon = w["icon"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(|s| format!("{base}/assets/gi/{s}.webp"));

    GenshinWeaponView {
        name,
        jp_name,
        url: format!("https://gi.nanoka.cc/weapon/{id}"),
        rarity,
        weapon_type,
        stats,
        passive_name,
        passive_desc,
        lore,
        icon,
    }
}

pub async fn fetch_weapon_view(
    http: &Client,
    base: &str,
    version: &str,
    id: &str,
    jp_name: Option<String>,
) -> Result<Option<GenshinWeaponView>> {
    let r = http
        .get(format!("{base}/gi/{version}/en/weapon/{id}.json"))
        .send()
        .await?;
    if r.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let w: Value = r.error_for_status()?.json().await.context("genshin weapon detail was not JSON")?;
    Ok(Some(parse_weapon_view(base, id, &w, jp_name)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::search;

    #[test]
    fn cleans_genshin_markup() {
        let c = Cleaner::new();
        let raw = "When she summons {LINK#N11500001}<color=#FFD780FF>Solo Dance</color>{/LINK}, deals <color=#99FFFFFF>AoE Cryo DMG</color>.\\nSecond line.";
        assert_eq!(c.clean(raw), "When she summons **Solo Dance**, deals AoE Cryo DMG.\nSecond line.");
    }

    #[tokio::test]
    #[ignore] // network: cargo test -- --ignored --nocapture
    async fn live() {
        let http = Client::new();
        let base = "https://static.nanoka.cc";
        let idx = fetch_index(&http, base).await.unwrap();
        println!("GI {} -> {} chars, {} weapons", idx.version, idx.chars.len(), idx.weapons.len());
        assert!(idx.chars.len() > 100);
        assert!(idx.weapons.len() > 150);
        for q in ["furina", "raiden", "フリーナ", "traveler pyro", ""] {
            let r: Vec<_> = search(&idx.chars, q, 6)
                .iter()
                .map(|c| format!("{} [★{} {} {}]", c.name, c.rarity, c.element, c.weapon))
                .collect();
            println!("{q:?} -> {r:?}");
        }
        let raw_tag = Regex::new(r"</?[a-zA-Z_][^>]*>|\{/?LINK").unwrap();
        let f = search(&idx.chars, "furina", 1)[0];
        let v = fetch_view(&http, base, &idx.version, &f.id, f.jp_name.clone()).await.unwrap().unwrap();
        println!("=== {} ({:?}) | ★{} {} {} | {} ===", v.name, v.jp_name, v.rarity, v.element, v.weapon, v.title);
        assert!(v.skills.len() >= 4);
        for sk in &v.skills {
            assert!(!raw_tag.is_match(&sk.desc), "raw tag in {}: {}", sk.name, sk.desc);
            println!("  [{}] {} | {} (len={})", sk.label, sk.name, sk.meta, sk.desc.chars().count());
        }
        for q in ["aquila", "mistsplitter"] {
            let w = search(&idx.weapons, q, 1)[0];
            let wv = fetch_weapon_view(&http, base, &idx.version, &w.id, w.jp_name.clone()).await.unwrap().unwrap();
            println!("=== WEAPON {} | ★{} {} | {} ===", wv.name, wv.rarity, wv.weapon_type, wv.stats);
            assert_eq!(wv.rarity, 5);
            assert_eq!(wv.weapon_type, "Sword");
            assert!(!wv.stats.is_empty());
            assert!(!wv.passive_desc.is_empty());
            assert!(!raw_tag.is_match(&wv.passive_desc), "raw tag in {}: {}", wv.name, wv.passive_desc);
        }
    }
}
