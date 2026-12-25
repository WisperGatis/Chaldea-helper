//! Honkai: Star Rail character & Light Cone data from nanoka.cc (English text, portraits, icons, multi-lang search).
use crate::search::{normalize, words_of, Searchable};
use anyhow::{anyhow, Context, Result};
use regex::Regex;
use reqwest::Client;
use serde_json::Value;
use std::collections::HashMap;
use tracing::warn;

/// Characters and light cones. `version` is the data version from the nanoka manifest.
#[derive(Default)]
pub struct HsrIndex {
    pub version: String,
    pub chars: Vec<HsrEntry>,
    pub lightcones: Vec<LightConeEntry>,
}

/// One character in autocomplete. `order` is the release number, so newer characters rank first.
pub struct HsrEntry {
    pub id: String,
    pub name: String,
    pub jp_name: Option<String>,
    pub rarity: u8,
    pub path: &'static str,
    pub element: &'static str,
    order: u64,
    haystack: String,
    words: Vec<String>,
    name_norm: String,
}

impl Searchable for HsrEntry {
    fn words(&self) -> &[String] {
        &self.words
    }
    fn haystack(&self) -> &str {
        &self.haystack
    }
    fn name_norm(&self) -> &str {
        &self.name_norm
    }
    fn order(&self) -> u64 {
        self.order
    }
}

/// One light cone (weapon) in autocomplete.
pub struct LightConeEntry {
    pub id: String,
    pub name: String,
    pub jp_name: Option<String>,
    pub rarity: u8,
    pub path: &'static str,
    order: u64,
    haystack: String,
    words: Vec<String>,
    name_norm: String,
}

impl Searchable for LightConeEntry {
    fn words(&self) -> &[String] {
        &self.words
    }
    fn haystack(&self) -> &str {
        &self.haystack
    }
    fn name_norm(&self) -> &str {
        &self.name_norm
    }
    fn order(&self) -> u64 {
        self.order
    }
}

/// Everything the light cone embed shows.
pub struct LightConeView {
    pub name: String,
    pub jp_name: Option<String>,
    pub url: String,
    pub rarity: u8,
    pub path: &'static str,
    pub stats: String,
    pub passive_name: String,
    pub passive_desc: String,
    pub lore: String,
    pub image: String,
}

/// One skill row in the character embed (Basic ATK, Skill, Ultimate, Talent, Traces, and so on).
pub struct Skill {
    pub label: String,
    pub name: String,
    pub desc: String,
    pub icon: Option<String>,
    pub meta: String,
}

/// Everything the character embed shows.
pub struct HsrView {
    pub name: String,
    pub jp_name: Option<String>,
    pub url: String,
    pub rarity: u8,
    pub path: &'static str,
    pub element: &'static str,
    pub faction: String,
    pub energy: u64,
    pub thumb: String,
    pub portrait: String,
    pub skills: Vec<Skill>,
}

fn st(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

/// Star rating from a rarity code. Anything unrecognised is shown as 4★.
fn rarity_num(s: &str) -> u8 {
    match s {
        "CombatPowerAvatarRarityType5" | "CombatPowerLightconeRarity5" => 5,
        "CombatPowerAvatarRarityType4" | "CombatPowerLightconeRarity4" => 4,
        "CombatPowerLightconeRarity3" => 3,
        _ => 4,
    }
}

/// Maps the internal path name (`Warrior`, `Rogue`...) to the in-game Path name (Destruction, The Hunt...).
fn path_label(s: &str) -> &'static str {
    match s {
        "Warrior" => "Destruction",
        "Rogue" => "The Hunt",
        "Mage" => "Erudition",
        "Shaman" => "Harmony",
        "Warlock" => "Nihility",
        "Knight" => "Preservation",
        "Priest" => "Abundance",
        "Memory" => "Remembrance",
        "Elation" => "Elation",
        _ => "Unknown",
    }
}

/// Maps the internal element name to the in-game one (Thunder becomes Lightning).
fn element_label(s: &str) -> &'static str {
    match s {
        "Physical" => "Physical",
        "Fire" => "Fire",
        "Ice" => "Ice",
        "Thunder" => "Lightning",
        "Wind" => "Wind",
        "Quantum" => "Quantum",
        "Imaginary" => "Imaginary",
        _ => "Unknown",
    }
}

/// The Trailblazer has a placeholder name. We replace it with "Trailblazer (Caelus · Path)"
/// or "(Stelle · Path)", depending on which gender model the icon belongs to. The second value
/// is extra search text (the Chinese/Japanese name).
fn display_name(raw_name: &str, icon: &str, path: &str) -> (String, &'static str) {
    if raw_name == "{NICKNAME}" {
        let (mc, extra) = if icon.starts_with("playerboy") {
            ("Caelus", "Caelus MC 開拓者")
        } else if icon.starts_with("playergirl") {
            ("Stelle", "Stelle MC 開拓者")
        } else {
            ("", "MC 開拓者")
        };
        let label = if mc.is_empty() {
            format!("Trailblazer ({path})")
        } else {
            format!("Trailblazer ({mc} · {path})")
        };
        (label, extra)
    } else {
        (raw_name.to_string(), "")
    }
}

/// Removes ruby (furigana) markers like `{RUBY_B#...}`. Those are pronunciation guides,
/// so they don't belong in names or search text.
fn strip_ruby(s: &str) -> String {
    let ruby = Regex::new(r"\{RUBY_[BE](?:#[^}]*)?\}").unwrap();
    ruby.replace_all(s, "").to_string()
}

/// Builds the character list from the nanoka object (keyed by id).
fn parse_chars(v: &Value) -> Result<Vec<HsrEntry>> {
    let obj = v
        .as_object()
        .context("hsr character list was not a JSON object")?;
    let mut out = Vec::with_capacity(obj.len());
    for (id, c) in obj {
        let raw_en = st(&c["en"]);
        if raw_en.is_empty() {
            continue;
        }
        let path = path_label(st(&c["baseType"]));
        let element = element_label(st(&c["damageType"]));
        let icon = st(&c["icon"]);
        let (name, extra_mc) = display_name(raw_en, icon, path);
        let ja_clean = strip_ruby(st(&c["ja"]));
        let zh = strip_ruby(st(&c["zh"]));
        let ko = strip_ruby(st(&c["ko"]));
        let jp_name = if ja_clean.is_empty() || ja_clean == "{NICKNAME}" {
            None
        } else {
            Some(ja_clean.clone())
        };
        let rarity = rarity_num(st(&c["rank"]));
        let order = c["release"]
            .as_u64()
            .unwrap_or_else(|| id.parse().unwrap_or(0));
        let text = format!("{name} {extra_mc} {ja_clean} {zh} {ko} {path} {element} {rarity}star");
        out.push(HsrEntry {
            id: id.clone(),
            order,
            words: words_of(&text),
            haystack: normalize(&text),
            name_norm: normalize(&name),
            name,
            jp_name,
            rarity,
            path,
            element,
        });
    }
    Ok(out)
}

/// Builds the light cone list. Same shape as the character list, with a sort key from rarity and id.
fn parse_lightcones(v: &Value) -> Result<Vec<LightConeEntry>> {
    let obj = v
        .as_object()
        .context("hsr lightcone list was not a JSON object")?;
    let mut out = Vec::with_capacity(obj.len());
    for (id, lc) in obj {
        let name = strip_ruby(st(&lc["en"]));
        if name.is_empty() {
            continue;
        }
        let ja_clean = strip_ruby(st(&lc["ja"]));
        let zh = strip_ruby(st(&lc["zh"]));
        let ko = strip_ruby(st(&lc["ko"]));
        let rarity = rarity_num(st(&lc["rank"]));
        let path = path_label(st(&lc["baseType"]));
        let order = (rarity as u64) * 100_000_000 + id.parse::<u64>().unwrap_or(0);
        let text = format!("{name} {ja_clean} {zh} {ko} {path} {rarity}star");
        out.push(LightConeEntry {
            id: id.clone(),
            order,
            words: words_of(&text),
            haystack: normalize(&text),
            name_norm: normalize(&name),
            name,
            jp_name: if ja_clean.is_empty() {
                None
            } else {
                Some(ja_clean)
            },
            rarity,
            path,
        });
    }
    Ok(out)
}

/// Looks up the current HSR data version, then downloads characters and light cones in parallel.
/// Characters are required. Light cones are optional.
pub async fn fetch_index(http: &Client, base: &str) -> Result<HsrIndex> {
    let manifest: Value = http
        .get(format!("{base}/manifest.json"))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await
        .context("nanoka manifest was not JSON")?;
    let hsr = &manifest["hsr"];
    let version = hsr["live"]
        .as_str()
        .or_else(|| hsr["latest"].as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("no hsr version in nanoka manifest"))?
        .to_string();

    let chars_fut = async {
        http.get(format!("{base}/hsr/{version}/character.json"))
            .send()
            .await?
            .error_for_status()?
            .json::<Value>()
            .await
            .context("hsr character list was not JSON")
    };
    let lcs_fut = async {
        http.get(format!("{base}/hsr/{version}/lightcone.json"))
            .send()
            .await?
            .error_for_status()?
            .json::<Value>()
            .await
            .context("hsr lightcone list was not JSON")
    };
    let (chars_res, lcs_res) = tokio::join!(chars_fut, lcs_fut);
    let chars = parse_chars(&chars_res?)?;
    let lightcones = match lcs_res.and_then(|v| parse_lightcones(&v)) {
        Ok(l) => l,
        Err(e) => {
            warn!("hsr lightcone list load failed: {e:#}");
            Vec::new()
        }
    };
    Ok(HsrIndex {
        version,
        chars,
        lightcones,
    })
}

/// Turns HSR's skill text into Discord text. Placeholders look like `#1[i]%`: the number
/// is the parameter index, `[i]`/`[f1]`/`[f2]` is the format, and a trailing `%` means percent.
struct Formatter {
    param_re: Regex,
    gender_re: Regex,
    ruby_re: Regex,
    tag_re: Regex,
}

impl Formatter {
    /// Compiles the regexes once. Reuse the same Formatter for a whole view.
    fn new() -> Self {
        Self {
            param_re: Regex::new(r"#(\d+)\[([^\]]+)\](%?)").unwrap(),
            gender_re: Regex::new(r"\{[FM]#([^}]*)\}\{[FM]#([^}]*)\}").unwrap(),
            ruby_re: Regex::new(r"\{RUBY_[BE](?:#[^}]*)?\}").unwrap(),
            tag_re: Regex::new(r"</?[a-zA-Z_][^>]*>").unwrap(),
        }
    }

    /// Strips ruby and tags from text that has no numbers to fill in (names, lore).
    fn clean_plain(&self, raw: &str) -> String {
        let s = self.ruby_re.replace_all(raw, "");
        let s = self.tag_re.replace_all(&s, "");
        s.trim().to_string()
    }

    /// Formats one parameter. Percent values are multiplied by 100 first, so 0.36 becomes "36%".
    fn format_num(val: f64, spec: &str, is_pct: bool) -> String {
        let scaled = if is_pct { val * 100.0 } else { val };
        let formatted = match spec {
            "i" => format!("{}", scaled.round() as i64),
            "f1" => format!("{scaled:.1}"),
            "f2" => format!("{scaled:.2}"),
            _ => format!("{scaled:.1}"),
        };
        if is_pct {
            format!("{formatted}%")
        } else {
            formatted
        }
    }

    /// Fills in the placeholders with one set of parameter values (no level comparison).
    fn format(&self, raw: &str, params: &[f64]) -> String {
        let s = raw
            .replace("\\n", "\n")
            .replace("{NICKNAME}", "Trailblazer");
        let s = self.ruby_re.replace_all(&s, "");
        let s = self.gender_re.replace_all(&s, "$1/$2");
        let s = self.param_re.replace_all(&s, |caps: &regex::Captures| {
            let idx = caps[1].parse::<usize>().ok().and_then(|n| n.checked_sub(1));
            let Some(&val) = idx.and_then(|i| params.get(i)) else {
                return caps[0].to_string();
            };
            let is_pct = &caps[3] == "%";
            format!("**{}**", Self::format_num(val, &caps[2], is_pct))
        });
        let s = self.tag_re.replace_all(&s, "");
        s.trim().to_string()
    }

    /// Like `format`, but shows "low → high" when a value changes between two levels
    /// (used for light cone superimposition 1 and 5).
    fn format_range(&self, raw: &str, p1: &[f64], p5: &[f64]) -> String {
        let s = raw
            .replace("\\n", "\n")
            .replace("{NICKNAME}", "Trailblazer");
        let s = self.ruby_re.replace_all(&s, "");
        let s = self.gender_re.replace_all(&s, "$1/$2");
        let s = self.param_re.replace_all(&s, |caps: &regex::Captures| {
            let idx = caps[1].parse::<usize>().ok().and_then(|n| n.checked_sub(1));
            let Some(&v1) = idx.and_then(|i| p1.get(i)) else {
                return caps[0].to_string();
            };
            let is_pct = &caps[3] == "%";
            let s1 = Self::format_num(v1, &caps[2], is_pct);
            if let Some(&v5) = idx.and_then(|i| p5.get(i)) {
                let s5 = Self::format_num(v5, &caps[2], is_pct);
                if s5 != s1 {
                    return format!("**{s1} → {s5}**");
                }
            }
            format!("**{s1}**")
        });
        let s = self.tag_re.replace_all(&s, "");
        s.trim().to_string()
    }
}

/// The parameter list at a given level. Falls back to the highest level present if the
/// requested one is missing.
fn params_for_level(skill: &Value, target_level: &str) -> Vec<f64> {
    let Some(levels) = skill["level"].as_object() else {
        return Vec::new();
    };
    let chosen = levels.get(target_level).or_else(|| {
        levels
            .iter()
            .filter_map(|(k, v)| Some((k.parse::<u32>().ok()?, v)))
            .max_by_key(|(k, _)| *k)
            .map(|(_, v)| v)
    });
    chosen
        .and_then(|l| l["param_list"].as_array())
        .map(|a| a.iter().filter_map(|x| x.as_f64()).collect())
        .unwrap_or_default()
}

/// Builds the skill icon URL from a raw icon path, keeping only the file name (without extension).
fn icon_url(base: &str, raw: &str) -> Option<String> {
    let stem = raw
        .rsplit('/')
        .next()?
        .trim_end_matches(".png")
        .trim_end_matches(".webp");
    if stem.is_empty() {
        None
    } else {
        Some(format!("{base}/assets/hsr/skillicons/{stem}.webp"))
    }
}

/// Builds the character embed: skill groups, memosprite skills (Remembrance), and traces.
fn parse_view(base: &str, id: &str, c: &Value, jp_name: Option<String>) -> HsrView {
    let fmt = Formatter::new();
    let path = path_label(st(&c["base_type"]));
    let element = element_label(st(&c["damage_type"]));
    let rarity = rarity_num(st(&c["rarity"]));
    let (name, _) = display_name(st(&c["name"]), st(&c["avatar_vo_tag"]), path);
    let faction = st(&c["chara_info"]["camp"]).to_string();
    let energy = c["sp_need"].as_u64().unwrap_or(0);

    // Map skill IDs to icons from skill_trees (point_type == 2) and collect major traces (point_type == 3).
    let mut skill_icons: HashMap<u64, String> = HashMap::new();
    let mut major_traces: Vec<(u64, String, String, Option<String>)> = Vec::new();
    if let Some(trees) = c["skill_trees"].as_object() {
        for node in trees.values() {
            let Some(first) = node
                .as_object()
                .and_then(|m| m.get("1").or_else(|| m.values().next()))
            else {
                continue;
            };
            let pt = first["point_type"].as_u64().unwrap_or(0);
            let ic = icon_url(base, st(&first["icon"]));
            if pt == 2 {
                if let (Some(ids), Some(url)) = (first["level_up_skill_id"].as_array(), ic) {
                    for sid in ids.iter().filter_map(|x| x.as_u64()) {
                        skill_icons.entry(sid).or_insert_with(|| url.clone());
                    }
                }
            } else if pt == 3 {
                let tname = fmt.clean_plain(st(&first["point_name"]));
                let params: Vec<f64> = first["param_list"]
                    .as_array()
                    .map(|a| a.iter().filter_map(|x| x.as_f64()).collect())
                    .unwrap_or_default();
                let tdesc = fmt.format(st(&first["point_desc"]), &params);
                if !tname.is_empty() && !tdesc.is_empty() {
                    let promo = first["avatar_promotion_limit"].as_u64().unwrap_or(0);
                    major_traces.push((promo, tname, tdesc, ic));
                }
            }
        }
    }
    major_traces.sort_by_key(|(p, _, _, _)| *p);

    // Collect skills sorted by numeric ID, then group them by type in the display order below.
    // Each group shows its numbers at a fixed level: basic ATK at 6, skills at 10, technique at 1.
    let mut raw_skills: Vec<(u64, &Value)> = c["skills"]
        .as_object()
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| Some((k.parse::<u64>().ok()?, v)))
                .collect()
        })
        .unwrap_or_default();
    raw_skills.sort_by_key(|(sid, _)| *sid);

    let mut skills = Vec::new();
    // (skill type in the data, label shown, level to read numbers from). `None` type means talent.
    const GROUPS: [(Option<&str>, &str, &str); 6] = [
        (Some("Normal"), "Basic ATK", "6"),
        (Some("BPSkill"), "Skill", "10"),
        (Some("Ultra"), "Ultimate", "10"),
        (None, "Talent", "10"),
        (Some("ElationDamage"), "Elation Skill", "10"),
        (Some("Maze"), "Technique", "1"),
    ];

    for (want_type, label, target_lv) in GROUPS {
        let matching: Vec<(u64, &Value)> = raw_skills
            .iter()
            .copied()
            .filter(|(_, sk)| {
                let t = sk["type"].as_str();
                t == want_type && !st(&sk["desc"]).is_empty()
            })
            .collect();
        if matching.is_empty() {
            continue;
        }
        // Several skills can share one type (e.g. enhanced variants). They're listed under the
        // first one's name, with each variant's own name as a sub-heading.
        let first_id = matching[0].0;
        let first_name = fmt.clean_plain(st(&matching[0].1["name"]));
        let icon = skill_icons.get(&first_id).cloned();

        let mut parts = Vec::new();
        for (_, sk) in &matching {
            let params = params_for_level(sk, target_lv);
            let body = fmt.format(st(&sk["desc"]), &params);
            if body.is_empty() {
                continue;
            }
            if matching.len() > 1 {
                let sname = fmt.clean_plain(st(&sk["name"]));
                parts.push(format!("**{sname}**\n{body}"));
            } else {
                parts.push(body);
            }
        }
        if parts.is_empty() {
            continue;
        }
        // Ultimate shows its energy cost. Other tags are shown except the internal MazeAttack one.
        let mut meta_parts = Vec::new();
        if want_type == Some("Ultra") && energy > 0 {
            meta_parts.push(format!("Energy {energy}"));
        }
        let tag = st(&matching[0].1["tag"]);
        if !tag.is_empty() && tag != "MazeAttack" {
            meta_parts.push(tag.to_string());
        }
        skills.push(Skill {
            label: label.into(),
            name: first_name,
            desc: parts.join("\n\n"),
            icon,
            meta: meta_parts.join(" · "),
        });
    }

    // Memosprite skills for Remembrance characters.
    if let Some(memo) = c["memosprite"].as_object() {
        let mname = fmt.clean_plain(memo.get("name").and_then(|x| x.as_str()).unwrap_or(""));
        if let Some(mskills) = memo.get("skills").and_then(|x| x.as_object()) {
            let mut mlist: Vec<(u64, &Value)> = mskills
                .iter()
                .filter_map(|(k, v)| Some((k.parse::<u64>().ok()?, v)))
                .collect();
            mlist.sort_by_key(|(k, _)| *k);
            let mut parts = Vec::new();
            for (_, sk) in mlist {
                let params = params_for_level(sk, "6");
                let body = fmt.format(st(&sk["desc"]), &params);
                if !body.is_empty() {
                    let sname = fmt.clean_plain(st(&sk["name"]));
                    parts.push(format!("**{sname}**\n{body}"));
                }
            }
            if !parts.is_empty() {
                skills.push(Skill {
                    label: "Memosprite".into(),
                    name: if mname.is_empty() {
                        "Memosprite Skills".into()
                    } else {
                        mname
                    },
                    desc: parts.join("\n\n"),
                    icon: None,
                    meta: String::new(),
                });
            }
        }
    }

    // Major Traces (A2 / A4 / A6) combined into one embed, labelled with the ascension they unlock at.
    if !major_traces.is_empty() {
        let first_icon = major_traces.iter().find_map(|(_, _, _, ic)| ic.clone());
        let body = major_traces
            .into_iter()
            .map(|(p, n, d, _)| {
                if p > 0 {
                    format!("**{n} (A{p})**\n{d}")
                } else {
                    format!("**{n}**\n{d}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        skills.push(Skill {
            label: "Traces".into(),
            name: "Bonus Abilities".into(),
            desc: body,
            icon: first_icon,
            meta: String::new(),
        });
    }

    HsrView {
        name,
        jp_name,
        url: format!("https://hsr.nanoka.cc/character/{id}"),
        rarity,
        path,
        element,
        faction,
        energy,
        thumb: format!("{base}/assets/hsr/avatarroundicon/{id}.webp"),
        portrait: format!("{base}/assets/hsr/avatardrawcard/{id}.webp"),
        skills,
    }
}

pub async fn fetch_view(
    http: &Client,
    base: &str,
    version: &str,
    id: &str,
    jp_name: Option<String>,
) -> Result<Option<HsrView>> {
    let r = http
        .get(format!("{base}/hsr/{version}/en/character/{id}.json"))
        .send()
        .await?;
    if r.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let c: Value = r
        .error_for_status()?
        .json()
        .await
        .context("hsr detail was not JSON")?;
    Ok(Some(parse_view(base, id, &c, jp_name)))
}

/// Light cone stats at its max level. The base values are the level-1 numbers, and each
/// `_add` value is the per-level increase.
fn format_lc_stats(stats: &Value) -> String {
    let Some(s) = stats.as_array().and_then(|a| a.last()) else {
        return String::new();
    };
    let lv = s["max_level"].as_u64().unwrap_or(80);
    let step = lv.saturating_sub(1) as f64;
    let hp = (s["base_hp"].as_f64().unwrap_or(0.0)
        + s["base_hp_add"].as_f64().unwrap_or(0.0) * step)
        .round() as i64;
    let atk = (s["base_attack"].as_f64().unwrap_or(0.0)
        + s["base_attack_add"].as_f64().unwrap_or(0.0) * step)
        .round() as i64;
    let def = (s["base_defence"].as_f64().unwrap_or(0.0)
        + s["base_defence_add"].as_f64().unwrap_or(0.0) * step)
        .round() as i64;
    format!("Lv.{lv}: **HP {hp}** · **ATK {atk}** · **DEF {def}**")
}

/// Builds the light cone embed: stats, the superimposition passive (1 vs 5), and lore.
fn parse_lightcone_view(
    base: &str,
    id: &str,
    lc: &Value,
    jp_name: Option<String>,
) -> LightConeView {
    let fmt = Formatter::new();
    let name = fmt.clean_plain(st(&lc["name"]));
    let rarity = rarity_num(st(&lc["rarity"]));
    let path = path_label(st(&lc["base_type"]));
    let stats = format_lc_stats(&lc["stats"]);

    let r = &lc["refinements"];
    let passive_name = fmt.clean_plain(st(&r["name"]));
    let p1 = params_for_level(r, "1");
    let p5 = params_for_level(r, "5");
    let passive_desc = fmt.format_range(st(&r["desc"]), &p1, &p5);
    let lore = fmt.clean_plain(st(&lc["desc"]));

    LightConeView {
        name,
        jp_name,
        url: format!("https://hsr.nanoka.cc/lightcone/{id}"),
        rarity,
        path,
        stats,
        passive_name,
        passive_desc,
        lore,
        image: format!("{base}/assets/hsr/lightconemaxfigures/{id}.webp"),
    }
}

pub async fn fetch_lightcone_view(
    http: &Client,
    base: &str,
    version: &str,
    id: &str,
    jp_name: Option<String>,
) -> Result<Option<LightConeView>> {
    let r = http
        .get(format!("{base}/hsr/{version}/en/lightcone/{id}.json"))
        .send()
        .await?;
    if r.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let lc: Value = r
        .error_for_status()?
        .json()
        .await
        .context("hsr lightcone detail was not JSON")?;
    Ok(Some(parse_lightcone_view(base, id, &lc, jp_name)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::search;

    #[test]
    fn formats_hsr_params_and_markup() {
        let fmt = Formatter::new();
        let raw = "Deals <color=#f29e38ff><unbreak>#1[i]%</unbreak></color> ATK DMG and boosts SPD by #2[f1] for #3[i] turns (<u>Bonus</u>).";
        assert_eq!(
            fmt.format(raw, &[2.4, 12.5, 3.0]),
            "Deals **240%** ATK DMG and boosts SPD by **12.5** for **3** turns (Bonus)."
        );
        assert_eq!(
            fmt.format_range(
                "CRIT DMG +#1[i]% for #2[i] turns.",
                &[0.36, 2.0],
                &[0.60, 2.0]
            ),
            "CRIT DMG +**36% → 60%** for **2** turns."
        );
    }

    #[tokio::test]
    #[ignore] // network: cargo test -- --ignored --nocapture
    async fn live() {
        let http = Client::new();
        let base = "https://static.nanoka.cc";
        let idx = fetch_index(&http, base).await.unwrap();
        println!(
            "HSR {} -> {} chars, {} lightcones",
            idx.version,
            idx.chars.len(),
            idx.lightcones.len()
        );
        assert!(idx.chars.len() > 70);
        assert!(idx.lightcones.len() > 80);
        for q in ["acheron", "firefly", "stelle", "aglaea", "黄泉", ""] {
            let r: Vec<_> = search(&idx.chars, q, 6)
                .iter()
                .map(|c| format!("{} [★{} {} {}]", c.name, c.rarity, c.path, c.element))
                .collect();
            println!("{q:?} -> {r:?}");
        }
        let raw_tag = Regex::new(r"</?[a-zA-Z_][^>]*>|#\d+\[").unwrap();
        for q in ["acheron", "aglaea", "stelle ice"] {
            let ch = search(&idx.chars, q, 1)[0];
            let v = fetch_view(&http, base, &idx.version, &ch.id, ch.jp_name.clone())
                .await
                .unwrap()
                .unwrap();
            println!(
                "=== {} ({:?}) | ★{} {} {} | E={} ===",
                v.name, v.jp_name, v.rarity, v.path, v.element, v.energy
            );
            assert!(v.skills.len() >= 5);
            for sk in &v.skills {
                assert!(
                    !raw_tag.is_match(&sk.desc),
                    "raw tag in {} {}: {}",
                    v.name,
                    sk.name,
                    sk.desc
                );
                println!(
                    "  [{}] {} | {} (len={})",
                    sk.label,
                    sk.name,
                    sk.meta,
                    sk.desc.chars().count()
                );
            }
        }
        let lc = search(&idx.lightcones, "along the passing shore", 1)[0];
        let lcv = fetch_lightcone_view(&http, base, &idx.version, &lc.id, lc.jp_name.clone())
            .await
            .unwrap()
            .unwrap();
        println!(
            "=== LIGHT CONE {} | ★{} {} | {} ===",
            lcv.name, lcv.rarity, lcv.path, lcv.stats
        );
        assert!(!lcv.stats.is_empty());
        assert!(!lcv.passive_desc.is_empty());
        assert!(
            !raw_tag.is_match(&lcv.passive_desc),
            "raw tag in {}: {}",
            lcv.name,
            lcv.passive_desc
        );
    }
}
