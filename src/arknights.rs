//! Arknights operator data from ArknightsGamedata (English text, M3 skills, talents, E2 stats, icons).
use crate::search::{normalize, words_of, Searchable};
use anyhow::{Context, Result};
use regex::Regex;
use reqwest::Client;
use serde_json::Value;
use std::collections::HashMap;

/// One operator in the autocomplete list. `id` is the Arknights internal id (e.g. "char_002_amiya").
pub struct ArknightsEntry {
    pub id: String,
    pub name: String,
    pub rarity: u8,
    pub class: &'static str,
    pub branch: String,
    order: u64,
    haystack: String,
    words: Vec<String>,
    name_norm: String,
    pub view: ArknightsView,
}

impl Searchable for ArknightsEntry {
    fn words(&self) -> &[String] { &self.words }
    fn haystack(&self) -> &str { &self.haystack }
    fn name_norm(&self) -> &str { &self.name_norm }
    fn order(&self) -> u64 { self.order }
}

/// One talent or skill row in the embed.
pub struct AkSkill {
    pub label: String,
    pub name: String,
    pub desc: String,
    pub icon: String,
    pub meta: String,
}

/// Everything the /arknights embed shows for one operator.
pub struct ArknightsView {
    pub name: String,
    pub url: String,
    pub rarity: u8,
    pub class: &'static str,
    pub branch: String,
    pub position: &'static str,
    pub tags: String,
    pub stats: String,
    pub trait_desc: String,
    pub thumb: String,
    pub portrait: String,
    pub skills: Vec<AkSkill>,
}

fn st(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

/// Star rating. Data uses either a 0-based number (0 = 1★) or a "TIER_n" string. Capped at 6★.
fn rarity_num(v: &Value) -> u8 {
    if let Some(n) = v.as_u64() {
        return (n + 1).min(6) as u8;
    }
    match st(v) {
        "TIER_6" => 6,
        "TIER_5" => 5,
        "TIER_4" => 4,
        "TIER_3" => 3,
        "TIER_2" => 2,
        "TIER_1" => 1,
        _ => 0,
    }
}

/// Maps the game's internal profession codes to the names players use. Returns None for
/// anything unknown, so those operators are skipped.
fn class_label(prof: &str) -> Option<&'static str> {
    match prof {
        "PIONEER" => Some("Vanguard"),
        "WARRIOR" => Some("Guard"),
        "TANK" => Some("Defender"),
        "SNIPER" => Some("Sniper"),
        "CASTER" => Some("Caster"),
        "MEDIC" => Some("Medic"),
        "SUPPORT" => Some("Supporter"),
        "SPECIAL" => Some("Specialist"),
        _ => None,
    }
}

fn position_label(pos: &str) -> &'static str {
    match pos {
        "MELEE" => "Melee",
        "RANGED" => "Ranged",
        _ => "All",
    }
}

/// "bearer_caster" -> "Bearer Caster": splits on '_' and capitalizes each word.
fn pretty_branch(sub: &str) -> String {
    if sub.is_empty() {
        return String::new();
    }
    sub.split('_')
        .filter(|s| !s.is_empty())
        .map(|w| {
            let mut cs = w.chars();
            match cs.next() {
                Some(first) => first.to_uppercase().to_string() + cs.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// How a skill charges its SP. Accepts the named form or the older numeric codes.
fn sp_type_label(v: &Value) -> &'static str {
    match v.as_str() {
        Some("INCREASE_WITH_TIME") => "Auto Recovery",
        Some("INCREASE_WHEN_ATTACK") => "Offensive Recovery",
        Some("INCREASE_WHEN_TAKEN_DAMAGE") => "Defensive Recovery",
        _ => match v.as_u64() {
            Some(1) => "Auto Recovery",
            Some(2) => "Offensive Recovery",
            Some(4) => "Defensive Recovery",
            _ => "",
        },
    }
}

/// When a skill activates (passive, manual or auto). Accepts names or numeric codes.
fn skill_trigger_label(v: &Value) -> &'static str {
    match v.as_str() {
        Some("PASSIVE") => "Passive",
        Some("MANUAL") => "Manual Trigger",
        Some("AUTO") => "Auto Trigger",
        _ => match v.as_u64() {
            Some(0) => "Passive",
            Some(1) => "Manual Trigger",
            Some(2) => "Auto Trigger",
            _ => "",
        },
    }
}

/// Turns Arknights description markup into Discord text. The game writes descriptions with
/// placeholders like `{atk:0%}` (filled from the "blackboard" values) and tags like `<@ba.vup>`.
struct Cleaner {
    bold_re: Regex,
    tag_re: Regex,
    var_re: Regex,
}

impl Cleaner {
    /// Compiles the three regexes. Build once per list, then reuse.
    fn new() -> Self {
        Self {
            bold_re: Regex::new(r"<(?:@ba\.(?:vup|kw|talpu)|\$ba\.[^>]*)>([^<]*)</>").unwrap(),
            tag_re: Regex::new(r"</?(?:[@$#][a-zA-Z0-9._-]+)?>").unwrap(),
            var_re: Regex::new(r"\{(-?)([^}:]+)(?::([^}]+))?\}").unwrap(),
        }
    }

    /// Fills in `{placeholders}` from the blackboard values, then converts the tags.
    /// `bb` maps lowercase keys to numbers. Unknown placeholders are left as they are.
    fn clean(&self, raw: &str, bb: &HashMap<String, f64>) -> String {
        // The data stores newlines as the two characters backslash-n.
        let s = raw.replace("\\n", "\n");
        let s = self.var_re.replace_all(&s, |caps: &regex::Captures| {
            let neg = &caps[1] == "-";
            let key = caps[2].to_lowercase();
            let Some(&raw_val) = bb.get(&key) else {
                return caps[0].to_string();
            };
            // `{-key}` means negate. The optional part after ':' is a format hint, e.g. "0%".
            let val = if neg { -raw_val } else { raw_val };
            let fmt = caps.get(3).map(|m| m.as_str()).unwrap_or("");
            // Percent: the value is a fraction (0.5 = 50%). Otherwise whole numbers print without decimals.
            if fmt.contains('%') {
                let pct = val * 100.0;
                if fmt.contains(".0") || fmt.contains(".1") {
                    format!("{pct:.1}%")
                } else {
                    format!("{}%", pct.round() as i64)
                }
            } else if fmt == "0" || (val.fract().abs() < 1e-6) {
                format!("{}", val.round() as i64)
            } else {
                format!("{val:.1}")
            }
        });
        // Highlighted spans become bold, then any remaining tags are removed.
        let s = self.bold_re.replace_all(&s, "**$1**");
        let s = self.tag_re.replace_all(&s, "");
        s.trim().to_string()
    }
}

/// Converts a skill's "blackboard" list (`[{key, value}, ...]`) into a lookup map. Keys are
/// lowercased because placeholders in the text are matched case-insensitively.
fn blackboard_map(arr: &Value) -> HashMap<String, f64> {
    let mut map = HashMap::new();
    if let Some(items) = arr.as_array() {
        for item in items {
            let key = st(&item["key"]).to_lowercase();
            if !key.is_empty() {
                if let Some(v) = item["value"].as_f64() {
                    map.insert(key, v);
                }
            }
        }
    }
    map
}

/// Stat line at the operator's maximum promotion ("E2 Lv.90" style). The last phase is the
/// highest promotion, and E-number is that phase's index.
fn format_stats(c: &Value) -> String {
    let Some(phases) = c["phases"].as_array() else {
        return String::new();
    };
    let e_num = phases.len().saturating_sub(1);
    let Some(kf) = phases.last().and_then(|p| p["attributesKeyFrames"].as_array()).and_then(|a| a.last()) else {
        return String::new();
    };
    let lv = kf["level"].as_u64().unwrap_or(0);
    let d = &kf["data"];
    let hp = d["maxHp"].as_i64().unwrap_or(0);
    let atk = d["atk"].as_i64().unwrap_or(0);
    let def = d["def"].as_i64().unwrap_or(0);
    let res = d["magicResistance"].as_f64().unwrap_or(0.0).round() as i64;
    let dp = d["cost"].as_i64().unwrap_or(0);
    let block = d["blockCnt"].as_i64().unwrap_or(0);
    format!("E{e_num} Lv.{lv}: **HP {hp}** · **ATK {atk}** · **DEF {def}** · **RES {res}** · **DP {dp}** · **Block {block}**")
}

/// Removes accents from Latin letters so names can be searched without them (see azurlane.rs).
fn fold_latin(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ā' | 'Á' | 'À' | 'Â' | 'Ä' | 'Ã' | 'Å' => out.push('a'),
            'ć' | 'č' | 'ç' | 'Ć' | 'Č' | 'Ç' => out.push('c'),
            'é' | 'è' | 'ê' | 'ë' | 'ē' | 'ę' | 'É' | 'È' | 'Ê' | 'Ë' => out.push('e'),
            'í' | 'ì' | 'î' | 'ï' | 'ī' | 'Í' | 'Ì' | 'Î' | 'Ï' => out.push('i'),
            'ł' | 'Ł' => out.push('l'),
            'ń' | 'ñ' | 'Ń' | 'Ñ' => out.push('n'),
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'ō' | 'Ó' | 'Ò' | 'Ô' | 'Ö' | 'Õ' | 'Ø' => out.push('o'),
            'ś' | 'š' | 'Ś' | 'Š' => out.push('s'),
            'ß' => out.push_str("ss"),
            'ú' | 'ù' | 'û' | 'ü' | 'ū' | 'Ú' | 'Ù' | 'Û' | 'Ü' => out.push('u'),
            'ý' | 'ÿ' | 'Ý' => out.push('y'),
            'ź' | 'ż' | 'ž' | 'Ź' | 'Ż' | 'Ž' => out.push('z'),
            _ => out.push(c),
        }
    }
    out
}

/// Builds the wiki link for an operator. Spaces become underscores, and other non-URL-safe
/// bytes are percent-encoded (non-ASCII letters become several %XX bytes).
fn wiki_url(name: &str) -> String {
    let encoded: String = name
        .replace(' ', "_")
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect();
    format!("https://arknights.wiki.gg/wiki/{encoded}")
}

/// Builds the operator list from the two game tables. `character_table` holds operators and
/// `skill_table` holds skill text, which is joined in by skill id.
fn parse_list(chars_v: &Value, skills_v: &Value, img_base: &str) -> Result<Vec<ArknightsEntry>> {
    let chars_obj = chars_v.as_object().context("arknights character_table was not a JSON object")?;
    let skills_obj = skills_v.as_object().context("arknights skill_table was not a JSON object")?;
    let cleaner = Cleaner::new();
    let empty_bb = HashMap::new();
    let mut out = Vec::with_capacity(450);

    // Only real playable operators: ids starting "char_", not flagged as unobtainable (event
    // tokens, enemies, and so on), with a known class and a rarity.
    for (id, c) in chars_obj {
        if !id.starts_with("char_") || c["isNotObtainable"].as_bool().unwrap_or(false) {
            continue;
        }
        let Some(class) = class_label(st(&c["profession"])) else {
            continue;
        };
        let name = st(&c["name"]).to_string();
        if name.is_empty() {
            continue;
        }
        let rarity = rarity_num(&c["rarity"]);
        if rarity == 0 {
            continue;
        }
        let branch = pretty_branch(st(&c["subProfessionId"]));
        let position = position_label(st(&c["position"]));
        let appellation = st(&c["appellation"]);
        let tags = c["tagList"]
            .as_array()
            .map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(" · "))
            .unwrap_or_default();

        let stats = format_stats(c);
        let trait_desc = cleaner.clean(st(&c["description"]), &empty_bb);

        // Operators with three or more promotions have a second portrait image ("_2").
        let phases_len = c["phases"].as_array().map(|a| a.len()).unwrap_or(1);
        let portrait_suffix = if phases_len >= 3 { "2" } else { "1" };
        let thumb = format!("{img_base}/avatar/{id}.png");
        let portrait = format!("{img_base}/portrait/{id}_{portrait_suffix}.png");

        let mut skills = Vec::new();

        // Talents combined into a single embed.
        if let Some(talents) = c["talents"].as_array() {
            let mut parts = Vec::new();
            for t in talents {
                let Some(cand) = t["candidates"].as_array().and_then(|a| a.last()) else {
                    continue;
                };
                let tname = st(&cand["name"]);
                let tbb = blackboard_map(&cand["blackboard"]);
                let tdesc = cleaner.clean(st(&cand["description"]), &tbb);
                if !tname.is_empty() && !tdesc.is_empty() {
                    parts.push(format!("**{tname}**\n{tdesc}"));
                }
            }
            if !parts.is_empty() {
                skills.push(AkSkill {
                    label: "Talents".into(),
                    name: "Operator Talents".into(),
                    desc: parts.join("\n\n"),
                    icon: thumb.clone(),
                    meta: String::new(),
                });
            }
        }

        // Operator Skills (M3 / max level). We always take the last level's text (the M3 version).
        if let Some(op_skills) = c["skills"].as_array() {
            for (idx, sref) in op_skills.iter().enumerate() {
                let sid = st(&sref["skillId"]);
                let Some(sd) = skills_obj.get(sid) else {
                    continue;
                };
                let Some(lv) = sd["levels"].as_array().and_then(|a| a.last()) else {
                    continue;
                };
                let sname = st(&lv["name"]).to_string();
                let bb = blackboard_map(&lv["blackboard"]);
                let sdesc = cleaner.clean(st(&lv["description"]), &bb);
                if sname.is_empty() || sdesc.is_empty() {
                    continue;
                }
                let icon_id = sd["iconId"].as_str().filter(|x| !x.is_empty()).unwrap_or(sid);
                let icon = format!("{img_base}/skill/skill_icon_{icon_id}.png");

                let sp = &lv["spData"];
                let sp_cost = sp["spCost"].as_i64().unwrap_or(0);
                let init_sp = sp["initSp"].as_i64().unwrap_or(0);
                let sp_type = sp_type_label(&sp["spType"]);
                let trigger = skill_trigger_label(&lv["skillType"]);
                let dur = lv["duration"].as_f64().unwrap_or(0.0);

                let mut meta_parts = Vec::new();
                if !sp_type.is_empty() && trigger != "Passive" {
                    meta_parts.push(sp_type.to_string());
                }
                if !trigger.is_empty() {
                    meta_parts.push(trigger.to_string());
                }
                if sp_cost > 0 {
                    meta_parts.push(format!("SP {init_sp}/{sp_cost}"));
                }
                if dur > 0.0 {
                    if dur.fract().abs() < 1e-6 {
                        meta_parts.push(format!("{}s", dur.round() as i64));
                    } else {
                        meta_parts.push(format!("{dur:.1}s"));
                    }
                }

                skills.push(AkSkill {
                    label: format!("Skill {}", idx + 1),
                    name: sname,
                    desc: sdesc,
                    icon,
                    meta: meta_parts.join(" · "),
                });
            }
        }

        // Sort key: rarity first, then the numeric part of the id (roughly release order).
        let order = (rarity as u64) * 100_000 + id.split('_').nth(1).and_then(|n| n.parse::<u64>().ok()).unwrap_or(0);
        let folded = fold_latin(&name);
        // `compact` drops apostrophes and hyphens, so "Amiya's" also matches "amiyas".
        let compact = folded.replace(['\'', '’', '-'], "");
        let text = format!("{name} {folded} {compact} {appellation} {class} {branch} {position} {rarity}star {tags}");
        let view = ArknightsView {
            name: name.clone(),
            url: wiki_url(&name),
            rarity,
            class,
            branch: branch.clone(),
            position,
            tags,
            stats,
            trait_desc,
            thumb,
            portrait,
            skills,
        };
        out.push(ArknightsEntry {
            id: id.clone(),
            order,
            words: words_of(&text),
            haystack: normalize(&text),
            name_norm: normalize(&name),
            name,
            rarity,
            class,
            branch,
            view,
        });
    }
    Ok(out)
}

/// Downloads both game tables in parallel, then builds the operator list.
pub async fn fetch_list(http: &Client, data_base: &str, img_base: &str) -> Result<Vec<ArknightsEntry>> {
    let chars_fut = async {
        http.get(format!("{data_base}/character_table.json"))
            .send().await?.error_for_status()?
            .json::<Value>().await.context("arknights character_table was not JSON")
    };
    let skills_fut = async {
        http.get(format!("{data_base}/skill_table.json"))
            .send().await?.error_for_status()?
            .json::<Value>().await.context("arknights skill_table was not JSON")
    };
    let (chars_res, skills_res) = tokio::join!(chars_fut, skills_fut);
    parse_list(&chars_res?, &skills_res?, img_base)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::search;

    #[test]
    fn cleans_arknights_tags_and_blackboard() {
        let c = Cleaner::new();
        let mut bb = HashMap::new();
        bb.insert("atk".into(), 1.8);
        bb.insert("stun_duration".into(), 1.5);
        let raw = "ATK <@ba.vup>+{atk:0%}</> and <$ba.stun>Stuns</> for <@ba.vup>{stun_duration}</>s.\n<@ba.rem>Note</>";
        assert_eq!(c.clean(raw, &bb), "ATK **+180%** and **Stuns** for **1.5**s.\nNote");
    }

    #[tokio::test]
    #[ignore] // network: cargo test arknights::tests::live -- --ignored --nocapture
    async fn live() {
        let http = Client::new();
        let data_base = "https://raw.githubusercontent.com/ArknightsAssets/ArknightsGamedata/master/en/gamedata/excel";
        let img_base = "https://raw.githubusercontent.com/yuanyan3060/ArknightsGameResource/main";
        let list = fetch_list(&http, data_base, img_base).await.unwrap();
        println!("Arknights -> {} operators", list.len());
        assert!(list.len() > 350);
        for q in ["silverash", "wisadel", "surtr", "amiya", ""] {
            let r: Vec<_> = search(&list, q, 5)
                .iter()
                .map(|o| format!("{} [★{} {}]", o.name, o.rarity, o.class))
                .collect();
            println!("{q:?} -> {r:?}");
        }
        let raw_tag = Regex::new(r"</?[@$#]ba\.|\{[a-z_]+(?::[^}]+)?\}").unwrap();
        let op = search(&list, "silverash", 1)[0];
        println!("=== {} | ★{} {} ({}) | {} ===", op.view.name, op.view.rarity, op.view.class, op.view.branch, op.view.stats);
        assert!(op.view.skills.len() >= 4);
        for sk in &op.view.skills {
            assert!(!raw_tag.is_match(&sk.desc), "raw tag/var in {}: {}", sk.name, sk.desc);
            println!("  [{}] {} | {} (len={})", sk.label, sk.name, sk.meta, sk.desc.chars().count());
        }
    }
}
