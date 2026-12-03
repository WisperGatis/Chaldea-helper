use anyhow::{anyhow, Context, Result};
use regex::Regex;
use reqwest::Client;

/// A thing we poll for a "version" string. A change in that string means an update.
pub struct Observation {
    pub source: &'static str,
    pub version: String,
    pub link: Option<String>,
}

const UA: &str = "chaldea-helper/0.1 (+update-notifier)";

pub fn client() -> Result<Client> {
    Ok(Client::builder()
        .user_agent(UA)
        .timeout(std::time::Duration::from_secs(30))
        .build()?)
}

/// Scrape the BlackMod page: first capture group of `re` is the version.
pub async fn blackmod(http: &Client, url: &str, re: &Regex) -> Result<Observation> {
    let body = http.get(url).send().await?.error_for_status()?.text().await?;
    let version = re
        .captures(&body)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
        .ok_or_else(|| anyhow!("version regex matched nothing on {url} (page layout changed?)"))?;
    Ok(Observation { source: "BlackMod APK", version, link: Some(url.to_string()) })
}

/// Atlas Academy's public API: JP app version + master data version.
pub async fn atlas_jp(http: &Client) -> Result<Observation> {
    let v: serde_json::Value = http
        .get("https://api.atlasacademy.io/info")
        .send().await?.error_for_status()?
        .json().await.context("atlas /info was not JSON")?;
    let jp = v.get("JP").ok_or_else(|| anyhow!("no JP key in atlas /info"))?;
    let app = jp.get("appVer").and_then(|x| x.as_str()).unwrap_or("?");
    let data = jp.get("dataVer").map(|x| x.to_string()).unwrap_or_else(|| "?".into());
    Ok(Observation {
        source: "Official JP (Atlas Academy)",
        version: format!("app {app} / data {data}"),
        link: Some("https://apps.atlasacademy.io/db/JP/".into()),
    })
}
