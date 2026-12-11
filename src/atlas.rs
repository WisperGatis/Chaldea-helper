//! Atlas Academy API: servant list (for autocomplete) and servant details.
use crate::search::{normalize, words_of, Searchable};
use anyhow::{Context, Result};
use reqwest::Client;
use serde_json::Value;
use std::collections::HashMap;
use tracing::warn;

const API: &str = "https://api.atlasacademy.io";

/// One row in the servant autocomplete list. The search fields (`haystack`, `words`,
/// `name_norm`) are precomputed once at load time so each keystroke stays cheap.
pub struct ServantEntry {
    pub collection_no: u32,
    /// Unique across the list: a name shared with another servant is suffixed (see `disambiguate`).
    pub name: String,
    pub class: String,
    pub rarity: u8,
    /// True when `name` was changed to tell it apart from another servant with the same name.
    pub clash: bool,
    /// Japanese name, kept so the title can show it next to a clashing English name.
    pub original: String,
    haystack: String, // normalized name + class + original name
    words: Vec<String>, // normalized words of name/class/original, for prefix matching
    name_norm: String,
}

impl ServantEntry {
    fn new(collection_no: u32, name: String, class: String, original: String, rarity: u8) -> Self {
        Self {
            collection_no,
            words: words_of(&format!("{name} {class} {original}")),
            haystack: normalize(&format!("{name} {class} {original}")),
            name_norm: normalize(&name),
            name, class, original, rarity,
            clash: false,
        }
    }
}

/// Capitalizes the first letter ("saber" -> "Saber"). Empty input gives an empty string.
pub fn title_case(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// Romanizations for servants Atlas hasn't translated yet, as (Japanese, English). These are not
/// official names. Keep old entries: boxes and comps saved earlier may still hold the Japanese.
const UNTRANSLATED: &[(&str, &str)] = &[
    ("ダイダロス", "Daedalus"),
    ("タマモアリア", "Tamamo Aria"),
    ("卑弥呼＆壱与", "Himiko & Iyo"),
    ("松永久秀", "Matsunaga Hisahide"),
    ("ダイナマイト利休", "Dynamite Rikyu"),
];

/// The English name for a known untranslated one; anything else is returned unchanged.
pub fn english_name(name: &str) -> &str {
    UNTRANSLATED.iter().find(|(jp, _)| *jp == name).map_or(name, |(_, en)| *en)
}

/// Downloads the JP servant list (the English name fields are in it too) and builds the
/// searchable entries. Entries with collection number 0 are placeholders, so they're skipped.
pub async fn fetch_list(http: &Client) -> Result<Vec<ServantEntry>> {
    let v: Vec<Value> = http
        .get(format!("{API}/export/JP/basic_servant_lang_en.json"))
        .send().await?.error_for_status()?
        .json().await.context("servant list was not JSON")?;
    // NA names are optional: without them, clashing names fall back to the class suffix.
    let na_names = fetch_na_names(http).await.unwrap_or_else(|e| {
        warn!("NA servant names unavailable, using class suffixes only: {e:#}");
        HashMap::new()
    });
    let mut out = Vec::new();
    for s in v {
        let no = s["collectionNo"].as_u64().unwrap_or(0) as u32;
        if no == 0 {
            continue;
        }
        // The Japanese name stays searchable through `original`.
        let name = english_name(s["name"].as_str().unwrap_or("?")).to_string();
        let original = s["originalName"].as_str().unwrap_or("").to_string();
        let class = title_case(s["className"].as_str().unwrap_or("?"));
        let rarity = s["rarity"].as_u64().unwrap_or(0) as u8;
        out.push(ServantEntry::new(no, name, class, original, rarity));
    }
    disambiguate(&mut out, &na_names);
    Ok(out)
}

/// Collection number -> NA English name, for servants NA has. Used only to tell clashing names apart.
async fn fetch_na_names(http: &Client) -> Result<HashMap<u32, String>> {
    let v: Vec<Value> = http
        .get(format!("{API}/export/NA/basic_servant.json"))
        .send().await?.error_for_status()?
        .json().await.context("NA servant list was not JSON")?;
    Ok(v.iter()
        .filter_map(|s| {
            let no = s["collectionNo"].as_u64().filter(|&n| n != 0)? as u32;
            Some((no, s["name"].as_str()?.to_string()))
        })
        .collect())
}

/// Atlas reuses English names across different servants (Ereshkigal Lancer and Space Ereshkigal,
/// Ibuki-Douji Saber and Berserker). Every entry that shares a name gets a new one: the NA name when
/// it differs from the shared one, otherwise the name plus the class in brackets.
fn disambiguate(list: &mut [ServantEntry], na_names: &HashMap<u32, String>) {
    let mut count: HashMap<String, usize> = HashMap::new();
    for s in list.iter() {
        *count.entry(normalize(&s.name)).or_default() += 1;
    }
    for s in list.iter_mut() {
        if count[&normalize(&s.name)] < 2 {
            continue;
        }
        let na = na_names.get(&s.collection_no).filter(|n| normalize(n) != normalize(&s.name));
        let name = match na {
            Some(n) => n.clone(),
            None => format!("{} ({})", s.name, class_label(&s.class)),
        };
        *s = ServantEntry::new(s.collection_no, name, s.class.clone(), s.original.clone(), s.rarity);
        s.clash = true;
    }
}

/// Splits the camel-cased class name for display: "BeastEresh" -> "Beast Eresh".
fn class_label(class: &str) -> String {
    let mut out = String::new();
    for c in class.chars() {
        if c.is_uppercase() && !out.is_empty() {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

impl Searchable for ServantEntry {
    fn words(&self) -> &[String] { &self.words }
    fn haystack(&self) -> &str { &self.haystack }
    fn name_norm(&self) -> &str { &self.name_norm }
    // Newer servants have higher collection numbers, so this makes new ones sort first on ties.
    fn order(&self) -> u64 { self.collection_no as u64 }
}

/// Fetches the full servant record for one region ("NA", "JP", ...).
/// `None` when the region doesn't have this servant (404), so the caller can fall back.
/// For JP we ask for English text (`?lang=en`) where Atlas provides it.
pub async fn fetch_nice(http: &Client, region: &str, collection_no: u32) -> Result<Option<Value>> {
    let lang = if region == "JP" { "?lang=en" } else { "" };
    let r = http.get(format!("{API}/nice/{region}/servant/{collection_no}{lang}")).send().await?;
    if r.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    Ok(Some(r.error_for_status()?.json().await?))
}

/// One skill or Noble Phantasm, ready to print. `meta` is the small line under the name
/// (cooldown for skills, card type and rank for NPs).
pub struct Ability {
    pub name: String,
    pub detail: String,
    pub icon: Option<String>,
    pub meta: String,
}

/// Everything the /servant embed needs, already pulled out of Atlas's JSON.
pub struct ServantView {
    pub name: String,
    pub original: String,
    pub class: String,
    pub rarity: u64,
    pub thumb: Option<String>,
    pub portrait: Option<String>,
    pub url: String,
    pub skills: Vec<Ability>,
    pub nps: Vec<Ability>,
}

/// Reads a JSON string, or "" if it isn't one. Saves writing `unwrap_or` everywhere.
fn s(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

/// For each group key keep the highest-priority entry (= the upgraded version of a skill/NP).
/// Atlas lists every upgrade level of a skill under the same `num`/`npNum`, so we want only
/// the newest one. The result is sorted by that key so skills show in slot order.
fn latest<'a>(arr: &'a [Value], key: &str) -> Vec<&'a Value> {
    let mut best: Vec<&Value> = Vec::new();
    for x in arr {
        match best.iter().position(|b| b[key] == x[key]) {
            Some(i) if x["priority"].as_i64() > best[i]["priority"].as_i64() => best[i] = x,
            Some(_) => {}
            None => best.push(x),
        }
    }
    best.sort_by_key(|x| x[key].as_i64().unwrap_or(0));
    best
}

/// NP type labels are Japanese on JP data; translate the known ones.
/// ASCII input (already English, e.g. on NA data) is returned as-is.
fn np_type(t: &str) -> String {
    const MAP: [(&str, &str); 14] = [
        ("対人", "Anti-Unit"), ("対軍", "Anti-Army"), ("対城", "Anti-Fortress"), ("対国", "Anti-Country"),
        ("対界", "Anti-World"), ("対粛正", "Anti-Purge"), ("対神", "Anti-Divine"), ("対魔", "Anti-Demon"),
        ("対星", "Anti-Planet"), ("対幻想", "Anti-Fantasy"), ("結界", "Barrier"), ("対陣", "Anti-Formation"),
        ("支援", "Support"), ("宝具", ""),
    ];
    if t.is_ascii() { return t.to_string(); }
    let mut out = t.to_string();
    for (jp, en) in MAP { out = out.replace(jp, en); }
    out = out.replace('／', "/");
    out.trim_matches('/').to_string()
}

/// Turns Atlas's raw servant JSON into a `ServantView`. `region` is used for the link back
/// to the Atlas DB page.
pub fn view(v: &Value, region: &str) -> ServantView {
    // JP text is Japanese: build English from structured effect data instead.
    // (`synth` = "synthesize": generate the English from the function data.)
    let synth = region == "JP";
    let skills = latest(v["skills"].as_array().map(|a| a.as_slice()).unwrap_or(&[]), "num")
        .into_iter()
        .map(|k| {
            let cd: Vec<i64> = k["coolDown"].as_array().map(|a| a.iter().filter_map(|x| x.as_i64()).collect()).unwrap_or_default();
            // Show "Cooldown 7 → 5" when the cooldown drops with upgrades, else a single number.
            let meta = match (cd.first(), cd.last()) {
                (Some(a), Some(b)) if a != b => format!("Cooldown {a} → {b}"),
                (Some(a), _) => format!("Cooldown {a}"),
                _ => String::new(),
            };
            Ability { name: s(&k["name"]), detail: if synth { crate::describe::describe(&k["functions"], false) } else { s(&k["detail"]) }, icon: k["icon"].as_str().map(String::from), meta }
        })
        .collect();
    let nps = latest(v["noblePhantasms"].as_array().map(|a| a.as_slice()).unwrap_or(&[]), "npNum")
        .into_iter()
        .map(|k| Ability {
            name: s(&k["name"]),
            detail: if synth { crate::describe::describe(&k["functions"], k["functions"].to_string().contains("svals2")) } else { s(&k["detail"]) },
            icon: k["icon"].as_str().map(String::from),
            meta: format!("{} · Rank {} · {}", match k["card"].as_str() { Some("1") => "Arts", Some("2") => "Buster", Some("3") => "Quick", Some(o) => o, None => "?" }, s(&k["rank"]), np_type(&s(&k["type"]))),
        })
        .collect();

    // Portrait: the ascension map is keyed by stage number as a string. Taking the largest key
    // ("4" > "3" > ...) gives the final-ascension art. Thumb: the stage-1 face icon.
    let asc = &v["extraAssets"]["charaGraph"]["ascension"];
    let portrait = asc.as_object().and_then(|m| m.keys().max().and_then(|k| m[k].as_str().map(String::from)));
    let thumb = v["extraAssets"]["faces"]["ascension"]["1"].as_str().map(String::from);
    ServantView {
        name: s(&v["name"]),
        original: s(&v["originalName"]),
        class: title_case(v["className"].as_str().unwrap_or("?")),
        rarity: v["rarity"].as_u64().unwrap_or(0),
        thumb, portrait,
        url: format!("https://apps.atlasacademy.io/db/{region}/servant/{}", v["collectionNo"]),
        skills, nps,
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_name_translates_only_known_names() {
        assert_eq!(english_name("ダイダロス"), "Daedalus");
        assert_eq!(english_name("Mash Kyrielight"), "Mash Kyrielight");
    }

    #[test]
    fn clashing_names_become_unique() {
        let mut list = vec![
            ServantEntry::new(196, "Ereshkigal".into(), "Lancer".into(), "エレシュキガル".into(), 5),
            ServantEntry::new(417, "Ereshkigal".into(), "BeastEresh".into(), "エレシュキガル".into(), 5),
            ServantEntry::new(299, "Ibuki-Douji".into(), "Saber".into(), "伊吹童子".into(), 5),
            ServantEntry::new(355, "Ibuki-Douji".into(), "Berserker".into(), "伊吹童子".into(), 5),
            ServantEntry::new(1, "Mash Kyrielight".into(), "Shielder".into(), "マシュ".into(), 4),
        ];
        // NA has a suffixed name for 355 only; 299 and 417 have the plain name on NA.
        let na: HashMap<u32, String> = [(355, "Ibuki-Douji (Berserker)"), (299, "Ibuki-Douji"), (417, "Ereshkigal")]
            .into_iter().map(|(n, s)| (n, s.to_string())).collect();
        disambiguate(&mut list, &na);
        let names: Vec<_> = list.iter().map(|s| (s.collection_no, s.name.as_str(), s.clash)).collect();
        assert_eq!(names, vec![
            (196, "Ereshkigal (Lancer)", true),
            (417, "Ereshkigal (Beast Eresh)", true),
            (299, "Ibuki-Douji (Saber)", true),
            (355, "Ibuki-Douji (Berserker)", true),
            (1, "Mash Kyrielight", false),
        ]);
        // Typing the class narrows to the right one, and the search fields follow the new name.
        let hit = crate::search::search(&list, "ereshkigal beast", 5);
        assert_eq!(hit.len(), 1);
        assert_eq!(hit[0].collection_no, 417);
    }

    // Network test: cargo test -- --ignored --nocapture
    #[tokio::test]
    #[ignore]
    async fn live_search_and_view() {
        let http = Client::new();
        let list = fetch_list(&http).await.unwrap();
        use crate::search::search;
        for q in ["Ibu", "ibuki douji", "ibuki saber", "伊吹", ""] {
            let r: Vec<_> = search(&list, q, 25).iter().map(|s| format!("{} {} #{}", s.name, s.class, s.collection_no)).collect();
            println!("{q:?} -> {r:?}");
        }
        assert!(search(&list, "ibu", 25).len() >= 2);
        for region in ["NA", "JP"] {
            let v = fetch_nice(&http, region, 299).await.unwrap();
            match v {
                Some(v) => {
                    let sv = view(&v, region);
                    println!("{region}: {} skills={} nps={} portrait={:?}", sv.name, sv.skills.len(), sv.nps.len(), sv.portrait);
                    for a in sv.skills.iter().chain(sv.nps.iter()) { println!("  [{}]\n{}", a.name, a.detail); }
                    println!("  np: {} | {}", sv.nps[0].name, sv.nps[0].meta);
                }
                None => println!("{region}: not found"),
            }
        }
    }
}
