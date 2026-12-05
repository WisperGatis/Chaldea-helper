//! Reverse: 1999 Arcanist & Psychube data from reverse1999.fandom.com (MediaWiki API).
use crate::search::{normalize, words_of, Searchable};
use anyhow::{Context, Result};
use regex::Regex;
use reqwest::Client;
use serde_json::Value;

#[derive(Default)]
pub struct R1999Index {
    pub arcanists: Vec<R1999Entry>,
    pub psychubes: Vec<R1999Entry>,
}

pub struct R1999Entry {
    pub title: String,
    order: u64,
    haystack: String,
    words: Vec<String>,
    name_norm: String,
}

impl Searchable for R1999Entry {
    fn words(&self) -> &[String] { &self.words }
    fn haystack(&self) -> &str { &self.haystack }
    fn name_norm(&self) -> &str { &self.name_norm }
    fn order(&self) -> u64 { self.order }
}

pub struct R1999Skill {
    pub title: String,
    pub desc: String,
}

pub struct ArcanistView {
    pub title: String,
    pub url: String,
    pub rarity: u8,
    pub afflatus: String,
    pub damage_type: String,
    pub tags: String,
    pub origin: String,
    pub release: String,
    pub image: Option<String>,
    pub sections: Vec<R1999Skill>,
}

pub struct PsychubeView {
    pub title: String,
    pub url: String,
    pub rarity: u8,
    pub label: String,
    pub stats: String,
    pub special_stat: String,
    pub amp_1: String,
    pub amp_5: String,
    pub impression: String,
    pub image: Option<String>,
}

async fn fetch_category(http: &Client, api: &str, category: &str) -> Result<Vec<R1999Entry>> {
    let mut out = Vec::new();
    let mut cmcontinue: Option<String> = None;
    let mut idx = 0u64;
    loop {
        let mut req = http.get(api).query(&[
            ("action", "query"),
            ("list", "categorymembers"),
            ("cmtitle", category),
            ("cmnamespace", "0"),
            ("cmlimit", "500"),
            ("format", "json"),
        ]);
        if let Some(ref c) = cmcontinue {
            req = req.query(&[("cmcontinue", c.as_str())]);
        }
        let v: Value = req.send().await?.error_for_status()?.json().await.context("r1999 category was not JSON")?;
        if let Some(arr) = v["query"]["categorymembers"].as_array() {
            for item in arr {
                let title = item["title"].as_str().unwrap_or("").trim().to_string();
                if title.is_empty() || title.contains('/') || title.starts_with("List of") || title == "Arcanists" || title == "Psychubes" {
                    continue;
                }
                idx += 1;
                out.push(R1999Entry {
                    order: idx,
                    words: words_of(&title),
                    haystack: normalize(&title),
                    name_norm: normalize(&title),
                    title,
                });
            }
        }
        match v["continue"]["cmcontinue"].as_str() {
            Some(c) if !c.is_empty() => cmcontinue = Some(c.to_string()),
            _ => break,
        }
    }
    Ok(out)
}

pub async fn fetch_index(http: &Client, api: &str) -> Result<R1999Index> {
    let (arcs, psys) = tokio::join!(
        fetch_category(http, api, "Category:Arcanists"),
        fetch_category(http, api, "Category:Psychubes"),
    );
    Ok(R1999Index {
        arcanists: arcs?,
        psychubes: psys.unwrap_or_default(),
    })
}

fn clean_wikitext(raw: &str) -> String {
    let comment_re = Regex::new(r"(?s)<!--.*?-->").unwrap();
    let br_re = Regex::new(r"(?i)<br\s*/?>").unwrap();
    let ref_re = Regex::new(r"(?s)<ref[^>]*>.*?</ref>|<ref[^/>]*/>").unwrap();
    let span_val = Regex::new(r#"(?i)<span[^>]*>([^<]+)</span>"#).unwrap();
    let tpl_kw = Regex::new(r"\{\{(?:Status|Effect|Color|Highlight|Tooltip|Skill)\|([^}|]+)(?:\|([^}|]+))?(?:\|[^}]*)?\}\}").unwrap();
    let tpl_any = Regex::new(r"\{\{[^{}]*\}\}").unwrap();
    let file_re = Regex::new(r"\[\[(?:File|Image):[^\]]+\]\]").unwrap();
    let link_re = Regex::new(r"\[\[(?:[^|\]]+\|)?([^\]]+)\]\]").unwrap();
    let html_re = Regex::new(r"</?[a-zA-Z][^>]*>").unwrap();
    let bold_re = Regex::new(r"'''([^']+)'''").unwrap();
    let ital_re = Regex::new(r"''([^']+)''").unwrap();

    let s = comment_re.replace_all(raw, "");
    let s = ref_re.replace_all(&s, "");
    let s = br_re.replace_all(&s, "\n");
    let s = span_val.replace_all(&s, "**$1**");
    let s = tpl_kw.replace_all(&s, |caps: &regex::Captures| {
        let txt = caps.get(2).map(|m| m.as_str()).unwrap_or(&caps[1]);
        format!("**{txt}**")
    });
    let s = tpl_any.replace_all(&s, "");
    let s = file_re.replace_all(&s, "");
    let s = link_re.replace_all(&s, "$1");
    let s = html_re.replace_all(&s, "");
    let s = bold_re.replace_all(&s, "**$1**");
    let s = ital_re.replace_all(&s, "*$1*");
    s.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('{') && !l.starts_with('|') && !l.starts_with('!'))
        .collect::<Vec<_>>()
        .join("\n")
}

fn extract_param(wikitext: &str, key: &str) -> String {
    let re = Regex::new(&format!(r"(?im)^\s*\|\s*{}\s*=\s*(.+)$", regex::escape(key))).unwrap();
    re.captures(wikitext)
        .map(|c| c[1].trim().to_string())
        .unwrap_or_default()
}

fn extract_section(wikitext: &str, heading: &str) -> String {
    let re = Regex::new(&format!(r"(?is)==\s*{}\s*==\s*(.*?)(?:\n==[^=]|$)", regex::escape(heading))).unwrap();
    re.captures(wikitext)
        .map(|c| c[1].trim().to_string())
        .unwrap_or_default()
}

fn wiki_url(title: &str) -> String {
    let encoded: String = title
        .replace(' ', "_")
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect();
    format!("https://reverse1999.fandom.com/wiki/{encoded}")
}

pub async fn fetch_arcanist(http: &Client, api: &str, title: &str) -> Result<Option<ArcanistView>> {
    let v: Value = http
        .get(api)
        .query(&[
            ("action", "query"),
            ("titles", title),
            ("prop", "revisions|pageimages"),
            ("rvprop", "content"),
            ("pithumbsize", "600"),
            ("redirects", "1"),
            ("format", "json"),
        ])
        .send().await?.error_for_status()?
        .json().await.context("r1999 arcanist response was not JSON")?;
    let Some(page) = v["query"]["pages"].as_object().and_then(|m| m.values().next()) else {
        return Ok(None);
    };
    let Some(wikitext) = page["revisions"][0]["*"].as_str() else {
        return Ok(None);
    };
    let actual_title = page["title"].as_str().unwrap_or(title).to_string();
    let image = page["thumbnail"]["source"].as_str().map(String::from);

    let rarity = extract_param(wikitext, "rarity").chars().filter(|c| c.is_ascii_digit()).collect::<String>().parse::<u8>().unwrap_or(5);
    let afflatus = clean_wikitext(&extract_param(wikitext, "attribute"));
    let damage_type = clean_wikitext(&extract_param(wikitext, "damage"));
    let tags = clean_wikitext(&extract_param(wikitext, "tags")).replace('\n', " · ");
    let origin = clean_wikitext(&extract_param(wikitext, "origin"));
    let release = clean_wikitext(&extract_param(wikitext, "release")).replace('\n', " · ");

    let mut sections = Vec::new();
    let upgrades = extract_section(wikitext, "Upgrades");
    if !upgrades.is_empty() {
        let mut ins_parts = Vec::new();
        for (k, label) in [("i1", "Insight I"), ("i2", "Insight II"), ("i3", "Insight III"), ("insight1", "Insight I"), ("insight2", "Insight II"), ("insight3", "Insight III")] {
            let val = clean_wikitext(&extract_param(&upgrades, k));
            if !val.is_empty() {
                ins_parts.push(format!("**{label}**\n{val}"));
            }
        }
        let body = if !ins_parts.is_empty() {
            ins_parts.join("\n\n")
        } else {
            clean_wikitext(&upgrades)
        };
        if !body.is_empty() {
            sections.push(R1999Skill { title: "Insights (Inheritance)".into(), desc: body });
        }
    }

    let incant = extract_section(wikitext, "Incantations");
    if !incant.is_empty() {
        let sub_re = Regex::new(r"(?m)^===\s*([^=]+?)\s*===").unwrap();
        let matches: Vec<_> = sub_re.find_iter(&incant).collect();
        if !matches.is_empty() {
            for (idx, m) in matches.iter().enumerate() {
                let heading = sub_re.captures(m.as_str()).map(|c| clean_wikitext(&c[1])).unwrap_or_default();
                let end = matches.get(idx + 1).map(|n| n.start()).unwrap_or(incant.len());
                let slice = &incant[m.end()..end];
                let mut lines = Vec::new();
                for k in ["1", "2", "3", "rank1", "rank2", "rank3", "desc", "effect", "description"] {
                    let val = clean_wikitext(&extract_param(slice, k));
                    if !val.is_empty() {
                        if matches!(k, "1" | "2" | "3") {
                            lines.push(format!("**★{k}:** {val}"));
                        } else {
                            lines.push(val);
                        }
                    }
                }
                let body = if !lines.is_empty() { lines.join("\n") } else { clean_wikitext(slice) };
                if !heading.is_empty() && !body.is_empty() {
                    sections.push(R1999Skill { title: heading, desc: body });
                }
            }
        } else {
            let body = clean_wikitext(&incant);
            if !body.is_empty() {
                sections.push(R1999Skill { title: "Incantations & Ultimate".into(), desc: body });
            }
        }
    }

    Ok(Some(ArcanistView {
        url: wiki_url(&actual_title),
        title: actual_title,
        rarity,
        afflatus,
        damage_type,
        tags,
        origin,
        release,
        image,
        sections,
    }))
}

pub async fn fetch_psychube(http: &Client, api: &str, title: &str) -> Result<Option<PsychubeView>> {
    let v: Value = http
        .get(api)
        .query(&[
            ("action", "query"),
            ("titles", title),
            ("prop", "revisions|pageimages"),
            ("rvprop", "content"),
            ("pithumbsize", "600"),
            ("redirects", "1"),
            ("format", "json"),
        ])
        .send().await?.error_for_status()?
        .json().await.context("r1999 psychube response was not JSON")?;
    let Some(page) = v["query"]["pages"].as_object().and_then(|m| m.values().next()) else {
        return Ok(None);
    };
    let Some(wikitext) = page["revisions"][0]["*"].as_str() else {
        return Ok(None);
    };
    let actual_title = page["title"].as_str().unwrap_or(title).to_string();
    let image = page["thumbnail"]["source"].as_str().map(String::from);

    let rarity = extract_param(wikitext, "Rarity").chars().filter(|c| c.is_ascii_digit()).collect::<String>().parse::<u8>().unwrap_or(6);
    let label = clean_wikitext(&extract_param(wikitext, "Label"));
    let atk = extract_param(wikitext, "ATK Max");
    let hp = extract_param(wikitext, "HP Max");
    let rdef = extract_param(wikitext, "RDEF Max");
    let mdef = extract_param(wikitext, "MDEF Max");
    let mut st_parts = Vec::new();
    if !atk.is_empty() { st_parts.push(format!("**ATK {atk}**")); }
    if !hp.is_empty() { st_parts.push(format!("**HP {hp}**")); }
    if !rdef.is_empty() { st_parts.push(format!("**R.DEF {rdef}**")); }
    if !mdef.is_empty() { st_parts.push(format!("**M.DEF {mdef}**")); }
    let stats = if st_parts.is_empty() { String::new() } else { format!("Lv.60: {}", st_parts.join(" · ")) };

    let stat_name = clean_wikitext(&extract_param(wikitext, "Stat Name"));
    let stat_max = clean_wikitext(&extract_param(wikitext, "Stat Max"));
    let special_stat = if !stat_name.is_empty() && !stat_max.is_empty() {
        format!("**{stat_name} {stat_max}**")
    } else {
        String::new()
    };

    let amp_1 = clean_wikitext(&extract_param(wikitext, "Amp1"));
    let amp_5 = clean_wikitext(&extract_param(wikitext, "Amp5"));
    let impression = clean_wikitext(&extract_param(wikitext, "Impression"));

    Ok(Some(PsychubeView {
        url: wiki_url(&actual_title),
        title: actual_title,
        rarity,
        label,
        stats,
        special_stat,
        amp_1,
        amp_5,
        impression,
        image,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::search;

    #[test]
    fn cleans_r1999_span_and_markup() {
        let raw = r#"Incantation Might +<span style="color: #ffac54;">20%</span>.<br>[[Mental DMG]]"#;
        assert_eq!(clean_wikitext(raw), "Incantation Might +**20%**.\nMental DMG");
    }

    #[tokio::test]
    #[ignore] // network: cargo test r1999::tests::live -- --ignored --nocapture
    async fn live() {
        let http = Client::new();
        let api = "https://reverse1999.fandom.com/api.php";
        let idx = fetch_index(&http, api).await.unwrap();
        println!("R1999 -> {} arcanists, {} psychubes", idx.arcanists.len(), idx.psychubes.len());
        assert!(idx.arcanists.len() > 80);
        assert!(idx.psychubes.len() > 30);
        let a = search(&idx.arcanists, "druvis", 1)[0];
        let v = fetch_arcanist(&http, api, &a.title).await.unwrap().unwrap();
        println!("=== {} | ★{} {} {} | sections={} ===", v.title, v.rarity, v.afflatus, v.damage_type, v.sections.len());
        let p = search(&idx.psychubes, "brave new world", 1)[0];
        let pv = fetch_psychube(&http, api, &p.title).await.unwrap().unwrap();
        println!("=== PSYCHUBE {} | ★{} | {} | {} ===", pv.title, pv.rarity, pv.stats, pv.special_stat);
        assert!(!pv.stats.is_empty());
        assert!(!pv.amp_1.is_empty());
    }
}
