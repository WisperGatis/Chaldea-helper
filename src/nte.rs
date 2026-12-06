//! Neverness to Everness (NTE) character & Arc (weapon) data from nanoka.cc (English text, portraits, icons, multi-lang search).
use crate::search::{normalize, words_of, Searchable};
use anyhow::{anyhow, Context, Result};
use regex::Regex;
use reqwest::Client;
use serde_json::Value;
use tracing::warn;

/// Characters and Arcs (NTE's weapons) with the data `version` they came from.
#[derive(Default)]
pub struct NteIndex {
    pub version: String,
    pub chars: Vec<NteEntry>,
    pub weapons: Vec<NteWeaponEntry>,
}

/// One character in autocomplete. `order` ranks higher rarity first, then higher ids.
pub struct NteEntry {
    pub id: String,
    pub name: String,
    pub jp_name: Option<String>,
    pub rarity: u8,
    pub element: String,
    order: u64,
    haystack: String,
    words: Vec<String>,
    name_norm: String,
}

impl Searchable for NteEntry {
    fn words(&self) -> &[String] { &self.words }
    fn haystack(&self) -> &str { &self.haystack }
    fn name_norm(&self) -> &str { &self.name_norm }
    fn order(&self) -> u64 { self.order }
}

/// One Arc (weapon) in autocomplete. `sub_stat` is its secondary stat, also searchable.
pub struct NteWeaponEntry {
    pub id: String,
    pub name: String,
    pub jp_name: Option<String>,
    pub rarity: u8,
    pub sub_stat: String,
    order: u64,
    haystack: String,
    words: Vec<String>,
    name_norm: String,
}

impl Searchable for NteWeaponEntry {
    fn words(&self) -> &[String] { &self.words }
    fn haystack(&self) -> &str { &self.haystack }
    fn name_norm(&self) -> &str { &self.name_norm }
    fn order(&self) -> u64 { self.order }
}

/// One ability row in the character embed.
pub struct NteSkill {
    pub label: String,
    pub name: String,
    pub desc: String,
}

/// Everything the NTE character embed shows.
pub struct NteView {
    pub name: String,
    pub jp_name: Option<String>,
    pub url: String,
    pub rarity: u8,
    pub element: String,
    pub faction: String,
    pub ability_name: String,
    pub tags: String,
    pub stats: String,
    pub summary: String,
    pub thumb: Option<String>,
    pub portrait: Option<String>,
    pub skills: Vec<NteSkill>,
}

/// Everything the Arc embed shows.
pub struct NteWeaponView {
    pub name: String,
    pub jp_name: Option<String>,
    pub url: String,
    pub rarity: u8,
    pub weapon_type: String,
    pub stats: String,
    pub effect_name: String,
    pub effect_desc: String,
    pub lore: String,
    pub icon: Option<String>,
}

fn st(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

/// Builds an image URL from a raw asset path. Strips any leading slash and a `.png`/`.webp`
/// extension, then always appends `.webp`.
fn asset_url(base: &str, raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_start_matches('/');
    if trimmed.is_empty() {
        None
    } else {
        let stem = trimmed.trim_end_matches(".png").trim_end_matches(".webp");
        Some(format!("{base}/assets/nte/{stem}.webp"))
    }
}

/// Builds the character list from the nanoka object (keyed by id). Entries without an English name are skipped.
fn parse_chars(v: &Value) -> Result<Vec<NteEntry>> {
    let obj = v.as_object().context("nte character list was not a JSON object")?;
    let mut out = Vec::with_capacity(obj.len());
    for (id, c) in obj {
        let name = st(&c["en"]).to_string();
        if name.is_empty() {
            continue;
        }
        let ja = st(&c["ja"]);
        let zh = st(&c["zh"]);
        let ko = st(&c["ko"]);
        let rarity = c["rarity"].as_u64().unwrap_or(4) as u8;
        let element = st(&c["element"]).to_string();
        let rank_tag = if rarity >= 5 { "S-rank" } else { "A-rank" };
        let order = (rarity as u64) * 100_000 + id.parse::<u64>().unwrap_or(0);
        let text = format!("{name} {ja} {zh} {ko} {element} {rarity}star {rank_tag}");
        out.push(NteEntry {
            id: id.clone(),
            order,
            words: words_of(&text),
            haystack: normalize(&text),
            name_norm: normalize(&name),
            name,
            jp_name: if ja.is_empty() { None } else { Some(ja.to_string()) },
            rarity,
            element,
        });
    }
    Ok(out)
}

/// Builds the Arc list. Here the sort key uses the list position (`idx`) rather than the id.
fn parse_weapons(v: &Value) -> Result<Vec<NteWeaponEntry>> {
    let obj = v.as_object().context("nte weapon list was not a JSON object")?;
    let mut out = Vec::with_capacity(obj.len());
    for (idx, (id, w)) in obj.iter().enumerate() {
        let name = st(&w["en"]).to_string();
        if name.is_empty() {
            continue;
        }
        let ja = st(&w["ja"]);
        let zh = st(&w["zh"]);
        let ko = st(&w["ko"]);
        let rarity = w["rarity"].as_u64().unwrap_or(4) as u8;
        let sub_stat = st(&w["sub"]).to_string();
        let rank_tag = if rarity >= 5 { "S-rank" } else { "A-rank" };
        let order = (rarity as u64) * 100_000 + (idx as u64);
        let text = format!("{name} {ja} {zh} {ko} {sub_stat} {rarity}star {rank_tag} arc");
        out.push(NteWeaponEntry {
            id: id.clone(),
            order,
            words: words_of(&text),
            haystack: normalize(&text),
            name_norm: normalize(&name),
            name,
            jp_name: if ja.is_empty() { None } else { Some(ja.to_string()) },
            rarity,
            sub_stat,
        });
    }
    Ok(out)
}

/// Looks up the current NTE data version, then downloads characters and Arcs in parallel.
/// Characters are required. Arcs are optional.
pub async fn fetch_index(http: &Client, base: &str) -> Result<NteIndex> {
    let manifest: Value = http
        .get(format!("{base}/manifest.json"))
        .send().await?.error_for_status()?
        .json().await.context("nanoka manifest was not JSON")?;
    let nte = &manifest["nte"];
    let version = nte["live"]
        .as_str()
        .or_else(|| nte["latest"].as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("no nte version in nanoka manifest"))?
        .to_string();

    let chars_fut = async {
        http.get(format!("{base}/nte/{version}/character.json"))
            .send().await?.error_for_status()?
            .json::<Value>().await.context("nte character list was not JSON")
    };
    let weps_fut = async {
        http.get(format!("{base}/nte/{version}/weapon.json"))
            .send().await?.error_for_status()?
            .json::<Value>().await.context("nte weapon list was not JSON")
    };
    let (chars_res, weps_res) = tokio::join!(chars_fut, weps_fut);
    let chars = parse_chars(&chars_res?)?;
    let weapons = match weps_res.and_then(|v| parse_weapons(&v)) {
        Ok(w) => w,
        Err(e) => {
            warn!("nte weapon list load failed: {e:#}");
            Vec::new()
        }
    };
    Ok(NteIndex { version, chars, weapons })
}

/// Cleans NTE text. Highlight tags become bold, other tags are dropped. Arc effects also fill in
/// `{n}` placeholders from their value lists.
struct Cleaner {
    bold_re: Regex,
    tag_re: Regex,
    param_re: Regex,
}

impl Cleaner {
    fn new() -> Self {
        Self {
            bold_re: Regex::new(r"<(?:NumGreen|lv|TextHLT|hot(?:\s+[^>]*)?)>([^<]*)</>").unwrap(),
            tag_re: Regex::new(r"</?(?:[a-zA-Z_][^>]*)?>").unwrap(),
            param_re: Regex::new(r"\{(\d+)\}").unwrap(),
        }
    }

    fn clean(&self, raw: &str) -> String {
        let s = raw.replace("\\n", "\n");
        let s = self.bold_re.replace_all(&s, "**$1**");
        let s = self.tag_re.replace_all(&s, "");
        s.trim().to_string()
    }

    /// Replaces `{n}` in an Arc effect with its value. Shows "first → last" when the value
    /// changes across levels. Placeholders with no matching value are left as they are.
    fn clean_weapon_effect(&self, raw: &str, values: &[Value]) -> String {
        let s = raw.replace("\\n", "\n");
        let s = self.param_re.replace_all(&s, |caps: &regex::Captures| {
            let Ok(idx) = caps[1].parse::<u64>() else {
                return caps[0].to_string();
            };
            let entry = values
                .iter()
                .find(|v| v["id_value"].as_u64() == Some(idx))
                .or_else(|| values.get(idx as usize));
            let Some(arr) = entry.and_then(|e| e["values"].as_array()) else {
                return caps[0].to_string();
            };
            let first = arr.first().and_then(|x| x.as_str()).unwrap_or("");
            let last = arr.last().and_then(|x| x.as_str()).unwrap_or("");
            if first.is_empty() {
                caps[0].to_string()
            } else if !last.is_empty() && last != first {
                format!("{first} → {last}")
            } else {
                first.to_string()
            }
        });
        let s = self.bold_re.replace_all(&s, "**$1**");
        let s = self.tag_re.replace_all(&s, "");
        s.trim().to_string()
    }
}

/// Maps the ability type to the label shown in the embed. Unknown types become "Ability".
fn ability_label(t: &str) -> &'static str {
    match t.to_lowercase().as_str() {
        "melee" => "Normal Attack",
        "skill" => "Skill",
        "ultraskill" => "Ultimate",
        "qte" => "QTE",
        "passive" => "Passive",
        "city" => "Life Skill",
        _ => "Ability",
    }
}

/// Builds the character embed. Passives and the Life Skill are combined into one entry at the
/// end. Other abilities each get their own entry.
fn parse_view(base: &str, id: &str, c: &Value, jp_name: Option<String>) -> NteView {
    let cleaner = Cleaner::new();
    let name = st(&c["name"]).to_string();
    let rarity = c["rarity"].as_u64().unwrap_or(4) as u8;
    // Prefer `element_name`; fall back to the raw `element` field when it's blank.
    let element = st(&c["element_name"])
        .trim()
        .is_empty()
        .then(|| st(&c["element"]))
        .unwrap_or_else(|| st(&c["element_name"]))
        .to_string();
    let faction = st(&c["faction"]).to_string();
    let ability_name = st(&c["ability_name"]).to_string();
    let tags = c["char_tags"]
        .as_array()
        .map(|a| a.iter().filter_map(|t| t["name"].as_str()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · "))
        .unwrap_or_default();

    let hp = c["hp"].as_i64().unwrap_or(0);
    let atk = c["atk"].as_i64().unwrap_or(0);
    let def = c["def"].as_i64().unwrap_or(0);
    let stats = if hp > 0 || atk > 0 {
        format!("Max Lv: **HP {hp}** · **ATK {atk}** · **DEF {def}**")
    } else {
        String::new()
    };
    let summary = cleaner.clean(st(&c["desc"]));
    let thumb = asset_url(base, st(&c["icon"]));
    let portrait = asset_url(base, st(&c["icon_gacha"]));

    let mut skills = Vec::new();
    let mut passive_parts = Vec::new();

    if let Some(arr) = c["abilities"].as_array() {
        for ab in arr {
            let ab_name = cleaner.clean(st(&ab["name"]));
            let ab_type = st(&ab["type"]);
            let label = ability_label(ab_type);
            let mut phase_parts = Vec::new();
            if let Some(phases) = ab["phases"].as_array() {
                for p in phases {
                    let pdesc = cleaner.clean(st(&p["desc"]));
                    if pdesc.is_empty() {
                        continue;
                    }
                    let pname = cleaner.clean(st(&p["name"]));
                    if !pname.is_empty() && !pname.eq_ignore_ascii_case(&ab_name) {
                        phase_parts.push(format!("**{pname}**\n{pdesc}"));
                    } else {
                        phase_parts.push(pdesc);
                    }
                }
            }
            if phase_parts.is_empty() {
                continue;
            }
            // Each ability's phases (its upgrade stages) are joined together as one description.
            let body = phase_parts.join("\n\n");
            if label == "Passive" || label == "Life Skill" {
                let tag = if label == "Life Skill" { " *(Life Skill)*" } else { "" };
                passive_parts.push(format!("**{ab_name}**{tag}\n{body}"));
            } else {
                skills.push(NteSkill {
                    label: label.into(),
                    name: ab_name,
                    desc: body,
                });
            }
        }
    }

    if !passive_parts.is_empty() {
        skills.push(NteSkill {
            label: "Passives".into(),
            name: "Passives & Life Skill".into(),
            desc: passive_parts.join("\n\n"),
        });
    }

    NteView {
        name,
        jp_name,
        url: format!("https://nte.nanoka.cc/character/{id}"),
        rarity,
        element,
        faction,
        ability_name,
        tags,
        stats,
        summary,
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
) -> Result<Option<NteView>> {
    let r = http
        .get(format!("{base}/nte/{version}/en/character/{id}.json"))
        .send()
        .await?;
    if r.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let c: Value = r.error_for_status()?.json().await.context("nte character detail was not JSON")?;
    Ok(Some(parse_view(base, id, &c, jp_name)))
}

/// Arc stat line. Shows the value at the highest level listed. A stat counts as flat (a number)
/// when its id ends in "Base" or it's ATK. Everything else is shown as a percentage.
fn format_weapon_stats(w: &Value) -> String {
    let Some(arr) = w["stats"].as_array() else {
        return String::new();
    };
    let mut parts = Vec::new();
    let mut max_lv = 0usize;
    for s in arr {
        let name = st(&s["name"]);
        let id_s = st(&s["id_stats"]);
        let Some(vals) = s["values"].as_array() else { continue };
        max_lv = max_lv.max(vals.len());
        let Some(last) = vals.last().and_then(|x| x.as_f64()) else { continue };
        let is_flat = id_s.ends_with("Base") || name == "ATK";
        if is_flat {
            parts.push(format!("**{name} {}**", last.round() as i64));
        } else {
            parts.push(format!("**{name} {last:.1}%**"));
        }
    }
    if parts.is_empty() {
        String::new()
    } else if max_lv > 0 {
        format!("Lv.{max_lv}: {}", parts.join(" · "))
    } else {
        parts.join(" · ")
    }
}

/// Builds the Arc embed: stats, the effect (with its values filled in), and the lore text.
fn parse_weapon_view(base: &str, id: &str, w: &Value, jp_name: Option<String>) -> NteWeaponView {
    let cleaner = Cleaner::new();
    let name = st(&w["name"]).to_string();
    let rarity = w["rarity"].as_u64().unwrap_or(4) as u8;
    let weapon_type = st(&w["type_name"]).to_string();
    let stats = format_weapon_stats(w);

    let eff = &w["effect"];
    let effect_name = st(&eff["name"]).to_string();
    let vals = eff["values"].as_array().map(|a| a.as_slice()).unwrap_or(&[]);
    let effect_desc = cleaner.clean_weapon_effect(st(&eff["description"]), vals);
    let lore = cleaner.clean(st(&w["description"]));
    let icon = asset_url(base, st(&w["icon"])).or_else(|| asset_url(base, st(&w["card_icon"])));

    NteWeaponView {
        name,
        jp_name,
        url: format!("https://nte.nanoka.cc/weapon/{id}"),
        rarity,
        weapon_type,
        stats,
        effect_name,
        effect_desc,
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
) -> Result<Option<NteWeaponView>> {
    let r = http
        .get(format!("{base}/nte/{version}/en/weapon/{id}.json"))
        .send()
        .await?;
    if r.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let w: Value = r.error_for_status()?.json().await.context("nte weapon detail was not JSON")?;
    Ok(Some(parse_weapon_view(base, id, &w, jp_name)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::search;
    use serde_json::json;

    #[test]
    fn cleans_nte_markup_and_arc_scaling() {
        let c = Cleaner::new();
        assert_eq!(
            c.clean("Performs <NumGreen>5</> hits, triggering <hot textstyle=\"TextEXPL\" param=\"x\">Eating Mode</> with <Zhou>Incantation DMG</>."),
            "Performs **5** hits, triggering **Eating Mode** with Incantation DMG."
        );
        let vals = vec![
            json!({"id_value": 0, "values": ["20%", "23%", "26%", "29%", "32%"]}),
            json!({"id_value": 1, "values": ["10", "10", "10", "10", "10"]}),
        ];
        assert_eq!(
            c.clean_weapon_effect("Max HP +<lv>{0}</> for <lv>{1}</>s.", &vals),
            "Max HP +**20% → 32%** for **10**s."
        );
    }

    #[tokio::test]
    #[ignore] // network: cargo test nte::tests::live -- --ignored --nocapture
    async fn live() {
        let http = Client::new();
        let base = "https://static.nanoka.cc";
        let idx = fetch_index(&http, base).await.unwrap();
        println!("NTE {} -> {} chars, {} weapons", idx.version, idx.chars.len(), idx.weapons.len());
        assert!(idx.chars.len() >= 20);
        assert!(idx.weapons.len() >= 40);
        let raw_tag = Regex::new(r"</?[a-zA-Z_][^>]*>|\{\d+\}").unwrap();
        let ch = search(&idx.chars, "sakiri", 1)[0];
        let v = fetch_view(&http, base, &idx.version, &ch.id, ch.jp_name.clone()).await.unwrap().unwrap();
        println!("=== {} ({:?}) | ★{} {} | {} ===", v.name, v.jp_name, v.rarity, v.element, v.stats);
        assert!(v.skills.len() >= 4);
        for sk in &v.skills {
            assert!(!raw_tag.is_match(&sk.desc), "raw tag in {}: {}", sk.name, sk.desc);
            println!("  [{}] {} (len={})", sk.label, sk.name, sk.desc.chars().count());
        }
        let w = search(&idx.weapons, "eternal waltz", 1)[0];
        let wv = fetch_weapon_view(&http, base, &idx.version, &w.id, w.jp_name.clone()).await.unwrap().unwrap();
        println!("=== ARC {} | ★{} {} | {} ===", wv.name, wv.rarity, wv.weapon_type, wv.stats);
        println!("  [{}] {}", wv.effect_name, wv.effect_desc);
        assert!(!wv.stats.is_empty());
        assert!(!wv.effect_desc.is_empty());
        assert!(!raw_tag.is_match(&wv.effect_desc), "raw tag in {}: {}", wv.name, wv.effect_desc);
    }
}
