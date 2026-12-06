use anyhow::{anyhow, Context, Result};
use regex::Regex;
use reqwest::Client;

/// One thing we looked up this tick. `version` is the string we compare against state.json;
/// a different value from last time means an update. `notes` and `link` are optional extras
/// that go into the Discord embed.
pub struct Observation {
    pub game: &'static str,
    pub source: &'static str,
    pub notes: Option<String>,
    pub version: String,
    pub link: Option<String>,
}

/// State key and footer label for the Atlas JP version check (also used by fgo_events).
pub const ATLAS_JP_SOURCE: &str = "Official JP (Atlas Academy)";

/// Sent with every request so site operators can tell who is calling.
const UA: &str = "chaldea-helper/0.1 (+update-notifier)";

/// Builds the shared HTTP client. A 30s timeout stops a hung site from stalling the poller.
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
    Ok(Observation { game: "FGO JP", source: "BlackMod APK", notes: None, version, link: Some(url.to_string()) })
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
        game: "FGO JP",
        notes: None,
        source: ATLAS_JP_SOURCE,
        version: format!("app {app} / data {data}"),
        link: Some("https://apps.atlasacademy.io/db/JP/".into()),
    })
}

/// Apple's public lookup API: current store version + release notes (works for NIKKE global/NA).
/// `bundle_id` identifies the app; `country` picks which regional App Store to ask.
pub async fn nikke_store(http: &Client, bundle_id: &str, country: &str) -> Result<Observation> {
    let v: serde_json::Value = http
        .get("https://itunes.apple.com/lookup")
        .query(&[("bundleId", bundle_id), ("country", country)])
        .send().await?.error_for_status()?
        .json().await.context("iTunes lookup was not JSON")?;
    let r = v["results"].get(0).ok_or_else(|| anyhow!("no app found for bundle id {bundle_id} in store '{country}'"))?;
    let version = r["version"].as_str().ok_or_else(|| anyhow!("no version in iTunes result"))?.to_string();
    Ok(Observation {
        game: "NIKKE",
        source: "NIKKE (NA, App Store)",
        version,
        notes: r["releaseNotes"].as_str().map(String::from),
        link: r["trackViewUrl"].as_str().map(String::from),
    })
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    #[ignore] // network: cargo test -- --ignored --nocapture
    async fn live_nikke() {
        let o = super::nikke_store(&super::client().unwrap(), "com.proximabeta.nikke", "us").await.unwrap();
        println!("{} {} {:?}", o.source, o.version, o.link);
        assert!(!o.version.is_empty());
    }
}
