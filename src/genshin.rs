//! Genshin Impact character data from nanoka.cc (English text, portraits, icons, multi-lang search).
use crate::search::{normalize, words_of, Searchable};
use anyhow::{anyhow, Context, Result};
use regex::Regex;
use reqwest::Client;
use serde_json::Value;

#[derive(Default)]
pub struct GenshinIndex {
    pub version: String,
    pub chars: Vec<GenshinEntry>,
}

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

pub struct Skill {
    pub label: String,
    pub name: String,
    pub desc: String,
    pub icon: Option<String>,
    pub meta: String,
}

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

fn rarity_num(s: &str) -> u8 {
    match s {
        "QUALITY_ORANGE" | "QUALITY_ORANGE_SP" => 5,
        "QUALITY_PURPLE" => 4,
        _ => 4,
    }
}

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

fn date_order(s: &str) -> u64 {
    s.get(..10)
        .unwrap_or(s)
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect::<String>()
        .parse()
        .unwrap_or(0)
}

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

fn parse_chars(v: &Value) -> Result<Vec<GenshinEntry>> {
    let obj = v.as_object().context("genshin character list was not a JSON object")?;
    let mut out = Vec::with_capacity(obj.len());
    for (id, c) in obj {
        let raw_en = st(&c["en"]);
        if raw_en.is_empty() {
            continue;
        }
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

    let v: Value = http
        .get(format!("{base}/gi/{version}/character.json"))
        .send().await?.error_for_status()?
        .json().await.context("genshin character list was not JSON")?;
    let chars = parse_chars(&v)?;
    Ok(GenshinIndex { version, chars })
}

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
        println!("GI {} -> {} chars", idx.version, idx.chars.len());
        assert!(idx.chars.len() > 100);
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
    }
}
