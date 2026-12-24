//! Blue Archive student data from SchaleDB (English text, icons, portraits, JP names for search).
use crate::search::{normalize, words_of, Searchable};
use anyhow::{Context, Result};
use regex::Regex;
use reqwest::Client;
use serde_json::Value;
use std::collections::HashMap;
use tracing::warn;

/// One student in autocomplete. `order` is SchaleDB's default sort, so the default list looks like the site.
pub struct StudentEntry {
    pub id: u64,
    pub name: String,
    pub role: String,
    pub bullet_type: String,
    pub school: String,
    pub rarity: u8,
    /// "month/day", or "-" if SchaleDB has none.
    pub birthday: String,
    pub view: StudentView,
    order: u64,
    haystack: String,
    words: Vec<String>,
    name_norm: String,
}

impl Searchable for StudentEntry {
    fn words(&self) -> &[String] { &self.words }
    fn haystack(&self) -> &str { &self.haystack }
    fn name_norm(&self) -> &str { &self.name_norm }
    fn order(&self) -> u64 { self.order }
}

/// One skill slot (EX, basic, enhanced, sub) with its description and cost line.
#[derive(Clone)]
pub struct Skill {
    pub label: String,
    pub name: String,
    pub desc: String,
    pub icon: Option<String>,
    pub meta: String,
}

/// Everything the /student embed shows. Most text fields are already localized to English.
#[derive(Clone)]
pub struct StudentView {
    pub name: String,
    pub jp_name: Option<String>,
    pub url: String,
    pub rarity: u8,
    pub squad: String,
    pub role: String,
    pub position: String,
    pub bullet_type: String,
    pub bullet_raw: String,
    pub armor_type: String,
    pub school: String,
    pub club: String,
    pub weapon_type: String,
    pub terrain: String,
    pub thumb: String,
    pub portrait: String,
    pub skills: Vec<Skill>,
}

fn st(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

/// Looks up a display string in the localization table: `loc[category][key]`.
/// If there's no translation, the raw key is used instead.
fn loc_str(loc: &Value, cat: &str, key: &str) -> String {
    loc[cat][key]
        .as_str()
        .map(String::from)
        .unwrap_or_else(|| key.to_string())
}

/// Terrain adaptation grade: 0 = D (worst) up to 5 = SS (best).
fn adapt(v: i64) -> &'static str {
    match v {
        0 => "D",
        1 => "C",
        2 => "B",
        3 => "A",
        4 => "S",
        5 => "SS",
        _ => "?",
    }
}

/// Turns SchaleDB skill text (with `<?1>`, `<b:Key>` and similar placeholders) into Discord text.
/// The regexes are built once and reused for every skill.
struct Formatter {
    param_re: Regex,
    kb_re: Regex,
    buff_re: Regex,
    bold_open: Regex,
    html_tag: Regex,
}

impl Formatter {
    fn new() -> Self {
        Self {
            param_re: Regex::new(r"<\?(\d+)>").unwrap(),
            kb_re: Regex::new(r"<kb:(\d+)>").unwrap(),
            buff_re: Regex::new(r"<([bdcs]):(\w+)(?:='([^']*)')?>").unwrap(),
            bold_open: Regex::new(r"<b(?:\s+[^>]*)?>").unwrap(),
            html_tag: Regex::new(r"</?[a-zA-Z_][^>]*>").unwrap(),
        }
    }

    /// Renders one skill's description. Placeholders are replaced in this order: numbers,
    /// knockback, buff names, then HTML-to-Discord formatting. Finally any leftover tags are removed.
    fn format_desc(&self, skill: &Value, loc: &Value) -> String {
        let mut s = st(&skill["Desc"]).to_string();

        // Substitute <?N> with max-level value from Parameters[N - 1].
        if let Some(params) = skill["Parameters"].as_array() {
            s = self.param_re.replace_all(&s, |caps: &regex::Captures| {
                let idx = caps[1].parse::<usize>().ok().and_then(|n| n.checked_sub(1));
                idx.and_then(|i| params.get(i))
                    .and_then(|p| p.as_array())
                    .and_then(|arr| arr.last())
                    .and_then(|v| v.as_str())
                    .map(|val| format!("**{val}**"))
                    .unwrap_or_else(|| caps[0].to_string())
            }).into_owned();
        }

        // Substitute <kb:N> with N-th Knockback effect scale * 2 (matching SchaleDB display).
        let knockbacks: Vec<i64> = skill["Effects"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter(|e| e["Type"].as_str() == Some("Knockback"))
                    .filter_map(|e| e["Scale"].as_array().and_then(|a| a.last()).and_then(|x| x.as_i64()))
                    .collect()
            })
            .unwrap_or_default();
        if !knockbacks.is_empty() {
            s = self.kb_re.replace_all(&s, |caps: &regex::Captures| {
                let idx = caps[1].parse::<usize>().ok().and_then(|n| n.checked_sub(1));
                idx.and_then(|i| knockbacks.get(i))
                    .map(|&v| format!("**{}**", v * 2))
                    .unwrap_or_else(|| caps[0].to_string())
            }).into_owned();
        }

        // Substitute <b:Key>, <d:Key>, <c:Key>, <s:Key> (with optional ='Override').
        // The letter picks a name table: b = buff, d = debuff, c = crowd control, s = special.
        let buff_names = &loc["BuffName"];
        s = self.buff_re.replace_all(&s, |caps: &regex::Captures| {
            // An explicit ='Name' in the text wins over the lookup.
            if let Some(override_name) = caps.get(3) {
                return override_name.as_str().to_string();
            }
            let prefix = match &caps[1] {
                "b" => "Buff_",
                "d" => "Debuff_",
                "c" => "CC_",
                "s" => "Special_",
                _ => "",
            };
            let key = format!("{prefix}{}", &caps[2]);
            buff_names[&key]
                .as_str()
                .unwrap_or(&caps[2])
                .to_string()
        }).into_owned();

        // Convert basic HTML formatting to Discord markdown and strip any remaining tags.
        s = self.bold_open.replace_all(&s, "**").into_owned();
        s = s.replace("</b>", "**")
            .replace("<i>", "*")
            .replace("</i>", "*")
            .replace("&times;", "×");
        s = self.html_tag.replace_all(&s, "").into_owned();
        s.trim().to_string()
    }
}

/// "Cost 5 → 4" style text from the skill's per-level cost list. Empty if there's no cost.
fn format_cost(skill: &Value) -> String {
    let costs: Vec<i64> = skill["Cost"]
        .as_array()
        .map(|a| a.iter().filter_map(|x| x.as_i64()).collect())
        .unwrap_or_default();
    match (costs.first(), costs.last()) {
        (Some(a), Some(b)) if a != b => format!("Cost {a} → {b}"),
        (Some(a), _) => format!("Cost {a}"),
        _ => String::new(),
    }
}

/// Builds one skill slot. `extra_meta` is an extra note for the meta line (e.g. "Bond Gear T2").
/// Returns None when the skill is missing or unnamed. Extra skills get appended to the description.
fn build_skill(fmt: &Formatter, base: &str, label: &str, skill: &Value, loc: &Value, extra_meta: &str) -> Option<Skill> {
    if !skill.is_object() {
        return None;
    }
    let name = st(&skill["Name"]).to_string();
    if name.is_empty() {
        return None;
    }
    let mut desc = fmt.format_desc(skill, loc);
    if let Some(extras) = skill["ExtraSkills"].as_array() {
        for ex in extras {
            let ex_name = st(&ex["Name"]);
            let ex_desc = fmt.format_desc(ex, loc);
            if ex_desc.is_empty() {
                continue;
            }
            let ex_cost = format_cost(ex);
            let header = match (ex_name.is_empty(), ex_cost.is_empty()) {
                (false, false) => format!("\n\n**{ex_name}** ({ex_cost})\n"),
                (false, true) => format!("\n\n**{ex_name}**\n"),
                (true, false) => format!("\n\n({ex_cost})\n"),
                (true, true) => "\n\n".to_string(),
            };
            desc.push_str(&header);
            desc.push_str(&ex_desc);
        }
    }

    let cost = format_cost(skill);
    let meta = match (cost.is_empty(), extra_meta.is_empty()) {
        (false, false) => format!("{cost} · {extra_meta}"),
        (false, true) => cost,
        (true, false) => extra_meta.to_string(),
        (true, true) => String::new(),
    };
    let icon = skill["Icon"]
        .as_str()
        .filter(|i| !i.is_empty())
        .map(|i| format!("{base}/images/skill/{i}.webp"));

    Some(Skill { label: label.to_string(), name, desc, icon, meta })
}

/// SchaleDB sends students either as an object keyed by id or as an array. This handles both.
fn iter_students(v: &Value) -> Vec<&Value> {
    if let Some(m) = v.as_object() {
        m.values().collect()
    } else if let Some(a) = v.as_array() {
        a.iter().collect()
    } else {
        Vec::new()
    }
}

/// Builds the student list from the English data, adding Japanese names from the JP data
/// when available (they're used for search only). Students without an id or name are skipped.
fn parse_students(base: &str, en: &Value, jp: Option<&Value>, loc: &Value) -> Vec<StudentEntry> {
    // Japanese (name, family name) by student id, for search.
    let jp_map: HashMap<u64, (&str, &str)> = jp
        .map(|j| {
            iter_students(j)
                .into_iter()
                .filter_map(|s| Some((s["Id"].as_u64()?, (st(&s["Name"]), st(&s["FamilyName"])))))
                .collect()
        })
        .unwrap_or_default();

    let fmt = Formatter::new();
    let mut out = Vec::new();
    for s in iter_students(en) {
        let Some(id) = s["Id"].as_u64() else { continue };
        let name = st(&s["Name"]).to_string();
        if name.is_empty() {
            continue;
        }
        let family = st(&s["FamilyName"]);
        let personal = st(&s["PersonalName"]);
        let (jp_name_str, jp_family) = jp_map.get(&id).copied().unwrap_or(("", ""));
        let jp_name = if jp_name_str.is_empty() { None } else { Some(jp_name_str.to_string()) };

        let squad = loc_str(loc, "SquadType", st(&s["SquadType"]));
        let role = loc_str(loc, "TacticRole", st(&s["TacticRole"]));
        let bullet_raw = st(&s["BulletType"]).to_string();
        let bullet_type = loc_str(loc, "BulletType", &bullet_raw);
        let armor_type = loc_str(loc, "ArmorType", st(&s["ArmorType"]));
        let school = loc_str(loc, "School", st(&s["School"]));
        let club = loc_str(loc, "Club", st(&s["Club"]));
        let position = st(&s["Position"]).to_string();
        let weapon_type = st(&s["WeaponType"]).to_string();
        let rarity = s["StarGrade"].as_u64().unwrap_or(0) as u8;
        let path_name = st(&s["PathName"]);

        let terrain = format!(
            "Urban {} · Outdoors {} · Indoors {}",
            adapt(s["StreetBattleAdaptation"].as_i64().unwrap_or(-1)),
            adapt(s["OutdoorBattleAdaptation"].as_i64().unwrap_or(-1)),
            adapt(s["IndoorBattleAdaptation"].as_i64().unwrap_or(-1)),
        );

        // Skills, in display order. Gear and weapon variants replace the base skill when present:
        // a student with a gear version shows "Noir Attack+" instead of the public one.
        let sk = &s["Skills"];
        let mut skills = Vec::new();
        if let Some(ex) = build_skill(&fmt, base, "EX Skill", &sk["Ex"], loc, "") {
            skills.push(ex);
        }
        if sk["GearPublic"].is_object() {
            if let Some(b) = build_skill(&fmt, base, "Basic Skill", &sk["GearPublic"], loc, "Bond Gear T2") {
                skills.push(b);
            }
        } else if let Some(b) = build_skill(&fmt, base, "Basic Skill", &sk["Public"], loc, "") {
            skills.push(b);
        }
        if sk["WeaponPassive"].is_object() {
            if let Some(p) = build_skill(&fmt, base, "Enhanced Skill", &sk["WeaponPassive"], loc, "Unique Weapon ★★") {
                skills.push(p);
            }
        } else if let Some(p) = build_skill(&fmt, base, "Enhanced Skill", &sk["Passive"], loc, "") {
            skills.push(p);
        }
        if let Some(sub) = build_skill(&fmt, base, "Sub Skill", &sk["ExtraPassive"], loc, "") {
            skills.push(sub);
        }

        // Search text: names, school, club, role and so on, plus SchaleDB's own search tags.
        let tags: Vec<&str> = s["SearchTags"]
            .as_array()
            .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
            .unwrap_or_default();
        let text = format!(
            "{name} {family} {personal} {jp_name_str} {jp_family} {} {school} {club} {role} {squad} {bullet_type} {armor_type} {weapon_type}",
            tags.join(" ")
        );

        let view = StudentView {
            name: name.clone(),
            jp_name,
            url: format!("{base}/student/{path_name}"),
            rarity,
            squad,
            role: role.clone(),
            position,
            bullet_type: bullet_type.clone(),
            bullet_raw,
            armor_type,
            school: school.clone(),
            club,
            weapon_type,
            terrain,
            thumb: format!("{base}/images/student/icon/{id}.webp"),
            portrait: format!("{base}/images/student/portrait/{id}.webp"),
            skills,
        };

        out.push(StudentEntry {
            id,
            order: s["DefaultOrder"].as_u64().unwrap_or(id),
            words: words_of(&text),
            haystack: normalize(&text),
            name_norm: normalize(&name),
            name,
            role,
            bullet_type,
            school,
            rarity,
            birthday: st(&s["BirthDay"]).to_string(),
            view,
        });
    }
    out
}

/// Downloads the English students, localization table and JP students in parallel.
/// English and localization are required. JP names are optional (search only), so their failure is logged, not fatal.
pub async fn fetch_list(http: &Client, base: &str) -> Result<Vec<StudentEntry>> {
    let en_fut = async {
        http.get(format!("{base}/data/en/students.min.json"))
            .send().await?.error_for_status()?
            .json::<Value>().await.context("schaledb en students was not JSON")
    };
    let loc_fut = async {
        http.get(format!("{base}/data/en/localization.min.json"))
            .send().await?.error_for_status()?
            .json::<Value>().await.context("schaledb localization was not JSON")
    };
    let jp_fut = async {
        http.get(format!("{base}/data/jp/students.min.json"))
            .send().await?.error_for_status()?
            .json::<Value>().await.context("schaledb jp students was not JSON")
    };

    let (en_res, loc_res, jp_res) = tokio::join!(en_fut, loc_fut, jp_fut);
    let en = en_res?;
    let loc = loc_res?;
    let jp = match jp_res {
        Ok(v) => Some(v),
        Err(e) => {
            warn!("schaledb jp names fetch failed (continuing with EN only): {e:#}");
            None
        }
    };
    Ok(parse_students(base, &en, jp.as_ref(), &loc))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::search;
    use serde_json::json;

    #[test]
    fn formats_descriptions_and_tags() {
        let fmt = Formatter::new();
        let loc = json!({
            "BuffName": {
                "Buff_ATK": "ATK",
                "Debuff_DEF": "DEF",
                "CC_Stunned": "Stun",
                "Special_Pray": "Invocation"
            }
        });
        let skill = json!({
            "Desc": "Deals <?1> damage and knocks back <kb:1>, decreasing <d:DEF> by <?2> and inflicting <c:Stunned>. Gains 1 <s:Stamp='Stamp of Praise'> (<b>2.5&times;</b> <b class='ba-col-explosion'>Explosive</b>, <i>max 3</i>).",
            "Parameters": [["274%", "521%"], ["15%", "28.5%"]],
            "Effects": [{"Type": "Knockback", "Scale": [40, 40]}]
        });
        let got = fmt.format_desc(&skill, &loc);
        assert_eq!(
            got,
            "Deals **521%** damage and knocks back **80**, decreasing DEF by **28.5%** and inflicting Stun. Gains 1 Stamp of Praise (**2.5×** **Explosive**, *max 3*)."
        );
    }

    #[test]
    fn parses_students_and_searches() {
        let loc = json!({
            "SquadType": {"Main": "STRIKER"},
            "TacticRole": {"DamageDealer": "Dealer"},
            "BulletType": {"Explosion": "Explosive"},
            "ArmorType": {"LightArmor": "Light"},
            "School": {"Gehenna": "Gehenna"},
            "Club": {"Kohshinjo68": "Problem Solver 68"},
            "BuffName": {"Buff_CriticalDamage": "Crit DMG", "Buff_CriticalChance": "Crit"}
        });
        let en = json!({
            "10000": {
                "Id": 10000,
                "DefaultOrder": 10,
                "PathName": "aru",
                "Name": "Aru",
                "FamilyName": "Rikuhachima",
                "PersonalName": "Aru",
                "SearchTags": ["dork"],
                "School": "Gehenna",
                "Club": "Kohshinjo68",
                "StarGrade": 3,
                "SquadType": "Main",
                "TacticRole": "DamageDealer",
                "Position": "Back",
                "BulletType": "Explosion",
                "ArmorType": "LightArmor",
                "WeaponType": "SR",
                "StreetBattleAdaptation": 4,
                "OutdoorBattleAdaptation": 2,
                "IndoorBattleAdaptation": 0,
                "Skills": {
                    "Ex": {
                        "Name": "Hard-Boiled Shot",
                        "Desc": "Deals <?1> damage.",
                        "Parameters": [["274%", "521%"]],
                        "Cost": [5, 4],
                        "Icon": "COMMON_SKILLICON_CIRCLE"
                    },
                    "Public": {
                        "Name": "Noir Attack",
                        "Desc": "Base <?1>.",
                        "Parameters": [["100%", "200%"]],
                        "Icon": "COMMON_SKILLICON_TARGET"
                    },
                    "GearPublic": {
                        "Name": "Noir Attack+",
                        "Desc": "Upgraded <?1>.",
                        "Parameters": [["150%", "290%"]],
                        "Icon": "COMMON_SKILLICON_TARGET"
                    },
                    "Passive": {
                        "Name": "Boss",
                        "Desc": "Increases <b:CriticalDamage> by <?1>.",
                        "Parameters": [["14%", "26.6%"]],
                        "Icon": "COMMON_SKILLICON_WEAPONBUFF"
                    },
                    "WeaponPassive": {
                        "Name": "Boss+",
                        "Desc": "Increases <b:CriticalDamage> by <?1> plus <?2>.",
                        "Parameters": [["26.6%"], ["2000"]],
                        "Icon": "COMMON_SKILLICON_WEAPONBUFF"
                    },
                    "ExtraPassive": {
                        "Name": "Outlaw",
                        "Desc": "Increases <b:CriticalChance> by <?1>.",
                        "Parameters": [["20%", "38.3%"]],
                        "Icon": "COMMON_SKILLICON_WEAPONBUFF"
                    }
                }
            }
        });
        let jp = json!({"10000": {"Id": 10000, "Name": "アル", "FamilyName": "陸八魔"}});
        let list = parse_students("https://schaledb.com", &en, Some(&jp), &loc);
        assert_eq!(list.len(), 1);
        for q in ["aru", "rikuhachima", "アル", "dork", "gehenna"] {
            assert_eq!(search(&list, q, 5).len(), 1, "query {q:?} should match");
        }
        let v = &list[0].view;
        assert_eq!(v.jp_name.as_deref(), Some("アル"));
        assert_eq!(v.terrain, "Urban S · Outdoors B · Indoors D");
        assert_eq!(v.skills.len(), 4);
        assert_eq!(v.skills[0].meta, "Cost 5 → 4");
        assert_eq!(v.skills[1].name, "Noir Attack+");
        assert_eq!(v.skills[1].meta, "Bond Gear T2");
        assert_eq!(v.skills[2].name, "Boss+");
        assert_eq!(v.skills[2].meta, "Unique Weapon ★★");
        assert_eq!(v.skills[2].desc, "Increases Crit DMG by **26.6%** plus **2000**.");
    }

    #[tokio::test]
    #[ignore] // network: cargo test -- --ignored --nocapture
    async fn live() {
        let http = Client::new();
        let base = "https://schaledb.com";
        let list = fetch_list(&http, base).await.unwrap();
        println!("{} students", list.len());
        assert!(list.len() > 200);
        for q in ["hina", "hina swim", "shina", "hoshino tank", "hoshino dealer", "アル", ""] {
            let r: Vec<_> = search(&list, q, 6)
                .iter()
                .map(|s| format!("{} [★{} {} {}]", s.name, s.rarity, s.role, s.school))
                .collect();
            println!("{q:?} -> {r:?}");
        }
        // Verify no raw markup tags survived in any student's skill descriptions.
        let raw_tag = Regex::new(r"</?[a-zA-Z?][^>]*>").unwrap();
        for s in &list {
            assert_eq!(s.view.skills.len(), 4, "{} missing skills", s.name);
            for sk in &s.view.skills {
                assert!(!raw_tag.is_match(&sk.desc), "raw tag in {} {}: {}", s.name, sk.name, sk.desc);
            }
        }
        let s = search(&list, "mika swim", 1)[0];
        println!("{} ({:?}) — {} | {}", s.view.name, s.view.jp_name, s.view.terrain, s.view.url);
        for sk in &s.view.skills {
            println!("[{}] {} | {}\n{}\n", sk.label, sk.name, sk.meta, sk.desc);
        }
    }
}
