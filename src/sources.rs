use anyhow::{anyhow, Context, Result};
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

/// State key and footer label for the Atlas JP version check (also used by events).
pub const ATLAS_JP_SOURCE: &str = "Official JP (Atlas Academy)";

/// Sent with every request so site operators can tell who is calling.
const UA: &str = "chaldea-helper/0.1 (+update-notifier)";

/// Builds the shared HTTP client. A 30s timeout stops a hung site from stalling the poller.
pub fn client() -> Result<Client> {
    Ok(Client::builder()
        .use_rustls_tls()
        .user_agent(UA)
        .timeout(std::time::Duration::from_secs(30))
        .build()?)
}

/// Apple's public lookup API: current store version + release notes.
/// `bundle_id` identifies the app; `country` picks which regional App Store to ask.
pub async fn app_store(
    http: &Client,
    game: &'static str,
    source: &'static str,
    bundle_id: &str,
    country: &str,
) -> Result<Observation> {
    let v: serde_json::Value = http
        .get("https://itunes.apple.com/lookup")
        .query(&[("bundleId", bundle_id), ("country", country)])
        .send().await?.error_for_status()?
        .json().await.context("iTunes lookup was not JSON")?;
    let r = v["results"].get(0).ok_or_else(|| anyhow!("no app found for bundle id {bundle_id} in store '{country}'"))?;
    let version = r["version"].as_str().ok_or_else(|| anyhow!("no version in iTunes result"))?.to_string();
    Ok(Observation {
        game,
        source,
        version,
        notes: r["releaseNotes"].as_str().map(String::from),
        link: r["trackViewUrl"].as_str().map(String::from),
    })
}

/// Official FGO JP App Store listing via Apple's public lookup API.
pub async fn fgo_jp_store(http: &Client, bundle_id: &str, country: &str) -> Result<Observation> {
    app_store(http, "FGO JP", "FGO JP (App Store)", bundle_id, country).await
}

/// Atlas Academy's public API: JP master data version.
pub async fn atlas_jp(http: &Client) -> Result<Observation> {
    let v: serde_json::Value = http
        .get("https://api.atlasacademy.io/info")
        .send().await?.error_for_status()?
        .json().await.context("atlas /info was not JSON")?;
    let jp = v.get("JP").ok_or_else(|| anyhow!("no JP key in atlas /info"))?;
    let version = atlas_version(jp);
    Ok(Observation {
        game: "FGO JP",
        notes: None,
        source: ATLAS_JP_SOURCE,
        version,
        link: Some("https://apps.atlasacademy.io/db/JP/".into()),
    })
}

fn atlas_version(jp: &serde_json::Value) -> String {
    let app = jp.get("appVer").and_then(|x| x.as_str());
    let data = jp.get("dataVer").map(|x| x.to_string());
    match (app, data.as_deref()) {
        (Some(a), Some(d)) => format!("app {a} / data {d}"),
        _ => match (
            jp.get("hash").and_then(|x| x.as_str()),
            jp.get("timestamp").and_then(|x| x.as_i64()),
        ) {
            (Some(h), Some(ts)) => format!("{} (ts {ts})", &h[..h.len().min(8)]),
            (Some(h), None) => h[..h.len().min(8)].to_string(),
            _ => format!("app {} / data {}", app.unwrap_or("?"), data.as_deref().unwrap_or("?")),
        },
    }
}

/// Official NIKKE (global/NA) App Store listing via Apple's public lookup API.
pub async fn nikke_store(http: &Client, bundle_id: &str, country: &str) -> Result<Observation> {
    app_store(http, "NIKKE", "NIKKE (NA, App Store)", bundle_id, country).await
}

/// Official Morimens App Store listing via Apple's public lookup API.
pub async fn morimens_store(http: &Client, bundle_id: &str, country: &str) -> Result<Observation> {
    app_store(http, "Morimens", "Morimens (App Store)", bundle_id, country).await
}

/// Official Silver Palace App Store listing (Elementa Games) via Apple's public lookup API.
pub async fn silver_palace_store(http: &Client, bundle_id: &str, country: &str) -> Result<Observation> {
    app_store(http, "Silver Palace", "Silver Palace (App Store)", bundle_id, country).await
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn atlas_version_handles_hash_and_app_ver() {
        assert_eq!(
            super::atlas_version(&json!({"hash": "abcdef1234567890", "timestamp": 1700000000})),
            "abcdef12 (ts 1700000000)"
        );
        assert_eq!(
            super::atlas_version(&json!({"appVer": "2.100.0", "dataVer": 42})),
            "app 2.100.0 / data 42"
        );
    }

    #[tokio::test]
    #[ignore] // network: cargo test -- --ignored --nocapture
    async fn live_fgo_jp_store() {
        let o = super::fgo_jp_store(&super::client().unwrap(), "com.aniplex.fategrandorder", "jp").await.unwrap();
        println!("{} {} {:?}", o.source, o.version, o.link);
        assert!(!o.version.is_empty());
    }

    #[tokio::test]
    #[ignore] // network: cargo test -- --ignored --nocapture
    async fn live_atlas_jp() {
        let o = super::atlas_jp(&super::client().unwrap()).await.unwrap();
        println!("{} {} {:?}", o.source, o.version, o.link);
        assert!(!o.version.is_empty());
        assert!(!o.version.contains('?'));
    }

    #[tokio::test]
    #[ignore] // network: cargo test -- --ignored --nocapture
    async fn live_morimens_store() {
        let o = super::morimens_store(&super::client().unwrap(), "com.qookkagames.z1.hk", "us").await.unwrap();
        println!("{} {} {:?}", o.source, o.version, o.link);
        assert!(!o.version.is_empty());
    }

    #[tokio::test]
    #[ignore] // network: cargo test -- --ignored --nocapture
    async fn live_silver_palace_store() {
        let o = super::silver_palace_store(&super::client().unwrap(), "com.elementagames.silverpalace.apple", "us").await.unwrap();
        println!("{} {} {:?}", o.source, o.version, o.link);
        assert!(!o.version.is_empty());
    }

    #[tokio::test]
    #[ignore] // network: cargo test -- --ignored --nocapture
    async fn live_nikke() {
        let o = super::nikke_store(&super::client().unwrap(), "com.proximabeta.nikke", "us").await.unwrap();
        println!("{} {} {:?}", o.source, o.version, o.link);
        assert!(!o.version.is_empty());
    }
}
