//! Path to Nowhere data from the community wiki's MediaWiki API.
use anyhow::{bail, Context, Result};
use crate::search::{normalize, words_of, Searchable};
use regex::Regex;
use serde_json::Value;
use std::collections::HashMap;

pub const API: &str = "https://pathtonowhere.wiki.gg/api.php";

pub struct Sinner {
    pub title: String,
    normalized: String,
    words: Vec<String>,
}
impl Searchable for Sinner {
    fn words(&self) -> &[String] { &self.words }
    fn haystack(&self) -> &str { &self.normalized }
    fn name_norm(&self) -> &str { &self.normalized }
    fn order(&self) -> u64 { 0 }
}

// SinnerPage transclusion is the wiki's roster; Category:Sinners contains templates.
pub async fn fetch_index(http: &reqwest::Client) -> Result<Vec<Sinner>> {
    let mut result = Vec::new();
    let mut continuation = String::new();
    loop {
        let value: Value = http.get(API).query(&[("action", "query"), ("list", "embeddedin"),
            ("eititle", "Template:SinnerPage"), ("einamespace", "0"), ("eilimit", "500"),
            ("eicontinue", &continuation), ("format", "json")]).send().await?.error_for_status()?.json().await?;
        let pages = value["query"]["embeddedin"].as_array().context("missing Sinner roster")?;
        for page in pages {
            if let Some(title) = page["title"].as_str() {
                if !title.contains('/') { result.push(Sinner { title: title.into(), normalized: normalize(title), words: words_of(title) }); }
            }
        }
        match value["continue"]["eicontinue"].as_str() {
            Some(next) if !next.is_empty() => continuation = next.to_string(),
            _ => break,
        }
    }
    if result.is_empty() { bail!("empty Sinner roster"); }
    Ok(result)
}

// Fields are top-level template parameters; preserve their text while removing presentation markup.
fn fields(wikitext: &str) -> HashMap<String, String> {
    let tag = Regex::new(r"<[^>]*>").unwrap();
    let link = Regex::new(r"\[\[(?:[^]|]*\|)?([^]]+)\]\]").unwrap();
    let mut result = HashMap::new();
    // Several stat parameters share one line; split only at pipe + parameter name.
    let param = Regex::new(r"\|\s*([A-Za-z][A-Za-z0-9_]*)\s*=").unwrap();
    let matches: Vec<_> = param.captures_iter(wikitext).collect();
    for (i, capture) in matches.iter().enumerate() {
        let whole = capture.get(0).unwrap();
        let end = matches.get(i + 1).map(|m| m.get(0).unwrap().start()).unwrap_or(wikitext.len());
        let key = capture.get(1).unwrap().as_str();
        let value = &wikitext[whole.end()..end];
        {
            let value = tag.replace_all(value.trim().trim_end_matches("}}"), "");
            let value = link.replace_all(&value, "$1");
            result.insert(key.trim().to_lowercase(), value.trim().to_string());
        }
    }
    result
}

pub async fn fetch_sinner(http: &reqwest::Client, title: &str) -> Result<HashMap<String, String>> {
    let v: Value = http.get(API).query(&[("action", "query"), ("titles", title), ("prop", "revisions"),
        ("rvprop", "content"), ("rvslots", "main"), ("format", "json")])
        .send().await?.error_for_status()?.json().await?;
    let page = v["query"]["pages"].as_object().and_then(|pages| pages.values().next()).context("missing Sinner page")?;
    let text = page["revisions"][0]["slots"]["main"]["*"].as_str().context("missing Sinner content")?;
    if !text.contains("{{SinnerPage") { bail!("page is not a Sinner"); }
    Ok(fields(text))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_fields_and_removes_markup() {
        let data = fields("{{SinnerPage\n | Name = Hecate\n | BADescription1 = Deal <span>105</span>% [[Damage|Magic Damage]].\n | HP90 = 3821 | ATK90 = 604\n}}");
        assert_eq!(data["hp90"], "3821");
        assert_eq!(data["name"], "Hecate");
        assert_eq!(data["badescription1"], "Deal 105% Magic Damage.");
    }
}
