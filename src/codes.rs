//! NIKKE redeem codes from the public BlablaLink feed, served by nikke-api.pages.dev (`GET /api/codes`).
//! The poller announces codes that become active; `/redeem-code` lists codes first seen recently.
use crate::{config::Config, guilds, notify::Dest};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serenity::builder::{CreateEmbed, CreateEmbedFooter};
use std::{collections::BTreeMap, path::PathBuf, sync::{Arc, RwLock}, time::{SystemTime, UNIX_EPOCH}};
use tracing::{info, warn};

/// Codes first seen within this many seconds count as "fresh" for `/redeem-code`.
pub const FRESH_SECS: u64 = 7 * 86_400;

/// One code from the feed. Fields the feed may omit default to empty/false/0.
#[derive(Deserialize, Clone)]
pub struct Code {
    pub code: String,
    #[serde(default)]
    pub regions: Vec<String>,
    #[serde(default)]
    pub active: bool,
    #[serde(default, rename = "validEnd")]
    pub valid_end: u64,
}

#[derive(Deserialize)]
struct Feed {
    #[serde(default)]
    codes: Vec<Code>,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub async fn fetch(http: &reqwest::Client, base: &str) -> Result<Vec<Code>> {
    let feed: Feed = http.get(format!("{base}/api/codes")).send().await?.error_for_status()?
        .json().await.context("codes feed was not JSON")?;
    Ok(feed.codes)
}

/// What is saved to `codes.json`.
#[derive(Default, Serialize, Deserialize)]
struct OnDisk {
    /// False until the first successful check, which records the codes already active without announcing them.
    #[serde(default)]
    baselined: bool,
    /// code -> unix time the bot first saw it active. 0 = already active when tracking started.
    #[serde(default)]
    seen: BTreeMap<String, u64>,
}

pub struct CodeStore {
    path: PathBuf,
    data: OnDisk,
}

impl CodeStore {
    /// Reads `codes.json`. A missing or unreadable file starts fresh (the next check baselines).
    pub async fn load(path: PathBuf) -> Self {
        let data = match tokio::fs::read(&path).await {
            Ok(b) => match serde_json::from_slice(&b) {
                Ok(v) => v,
                Err(e) => {
                    tracing::warn!("could not parse {}: {e}; starting fresh", path.display());
                    guilds::set_aside(&path).await;
                    OnDisk::default()
                }
            },
            Err(_) => OnDisk::default(),
        };
        Self { path, data }
    }

    /// Copy of the first-seen map, for the command to read without holding the lock.
    pub fn seen(&self) -> BTreeMap<String, u64> {
        self.data.seen.clone()
    }

    /// Path and serialized bytes, copied out so the lock isn't held during the file write.
    fn snapshot(&self) -> Result<(PathBuf, Vec<u8>)> {
        Ok((self.path.clone(), serde_json::to_vec_pretty(&self.data)?))
    }
}

async fn save(store: &RwLock<CodeStore>) -> Result<()> {
    let _saving = guilds::SAVE_LOCK.lock().await;
    let (path, bytes) = store.read().unwrap().snapshot()?;
    guilds::write_file(&path, &bytes).await
}

/// Background loop: checks the feed every `CHECK_INTERVAL_HOURS` and announces newly active codes.
pub async fn run(cfg: Arc<Config>, http: reqwest::Client, dest: Arc<Dest>, store: Arc<RwLock<CodeStore>>) {
    let mut ticker = tokio::time::interval(cfg.interval);
    loop {
        ticker.tick().await;
        let result = check(&cfg.nikke_api, &http, &dest, &store).await;
        crate::health::record("NIKKE redeem codes", &result);
        if let Err(e) = result {
            warn!("NIKKE code check failed: {e:#}");
        }
    }
}

async fn check(base: &str, http: &reqwest::Client, dest: &Dest, store: &RwLock<CodeStore>) -> Result<()> {
    let codes = fetch(http, base).await?;
    let (baselined, new): (bool, Vec<Code>) = {
        let s = store.read().unwrap();
        let new = codes.iter().filter(|c| c.active && !s.data.seen.contains_key(&c.code)).cloned().collect();
        (s.data.baselined, new)
    };

    if !baselined {
        {
            let mut s = store.write().unwrap();
            for c in codes.iter().filter(|c| c.active) {
                s.data.seen.insert(c.code.clone(), 0);
            }
            s.data.baselined = true;
        }
        info!("NIKKE codes baselined ({} active)", codes.iter().filter(|c| c.active).count());
        return save(store).await;
    }
    if new.is_empty() {
        return Ok(());
    }

    // Record codes only after the announcement goes out, so a failed send is retried next time.
    dest.send("NIKKE", announce_embed(&new)).await?;
    let now = now();
    {
        let mut s = store.write().unwrap();
        for c in &new {
            s.data.seen.insert(c.code.clone(), now);
        }
    }
    info!("announced {} new NIKKE code(s)", new.len());
    save(store).await
}

/// One line per code: the code in backticks (easy to copy), target regions, and expiry.
fn code_line(c: &Code) -> String {
    let regions = if c.regions.is_empty() { "all regions".to_string() } else { c.regions.join(", ") };
    if c.valid_end > 0 {
        format!("`{}` · {regions} · ends <t:{}:R>", c.code, c.valid_end)
    } else {
        format!("`{}` · {regions}", c.code)
    }
}

fn lines(codes: &[&Code]) -> String {
    codes.iter().take(25).map(|c| code_line(c)).collect::<Vec<_>>().join("\n")
}

fn announce_embed(new: &[Code]) -> CreateEmbed {
    let refs: Vec<&Code> = new.iter().collect();
    let title = if new.len() == 1 { "🎁 New NIKKE redeem code" } else { "🎁 New NIKKE redeem codes" };
    CreateEmbed::new()
        .title(title)
        .description(lines(&refs))
        .colour(0xE5B93C)
        .footer(CreateEmbedFooter::new("Enter it in the game's redeem-code box · Source: BlablaLink feed via nikke-api.pages.dev"))
}

/// Active codes the bot first saw within `FRESH_SECS`. Baseline codes are stored as 0, so they never count.
pub fn fresh_codes<'a>(codes: &'a [Code], seen: &BTreeMap<String, u64>, now: u64) -> Vec<&'a Code> {
    codes
        .iter()
        .filter(|c| c.active)
        .filter(|c| matches!(seen.get(&c.code), Some(&t) if t > 0 && now.saturating_sub(t) <= FRESH_SECS))
        .collect()
}

/// The `/redeem-code` reply: codes first seen in the last week, or else the codes still active.
pub fn command_embed(codes: &[Code], seen: &BTreeMap<String, u64>, now: u64) -> CreateEmbed {
    let active: Vec<&Code> = codes.iter().filter(|c| c.active).collect();
    let fresh = fresh_codes(codes, seen, now);
    let embed = if !fresh.is_empty() {
        CreateEmbed::new().title("NIKKE redeem codes added in the last 7 days").description(lines(&fresh))
    } else if active.is_empty() {
        CreateEmbed::new().title("NIKKE redeem codes").description("No NIKKE codes are active right now.")
    } else {
        CreateEmbed::new()
            .title("NIKKE redeem codes")
            .description(format!("No new codes in the last 7 days. Still active:\n{}", lines(&active)))
    };
    embed
        .colour(0x7BC67B)
        .footer(CreateEmbedFooter::new("Rewards aren't listed in the feed · Source: BlablaLink feed via nikke-api.pages.dev"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(c: &str, active: bool) -> Code {
        Code { code: c.into(), regions: vec!["GLOBAL".into()], active, valid_end: 0 }
    }

    #[test]
    fn fresh_codes_are_recent_and_active_only() {
        let now = 1_000_000_000;
        let list = vec![code("NEW", true), code("OLD", true), code("BASE", true), code("GONE", false)];
        let seen = BTreeMap::from([
            ("NEW".to_string(), now - 100),
            ("OLD".to_string(), now - FRESH_SECS - 1),
            ("BASE".to_string(), 0),
            ("GONE".to_string(), now - 100),
        ]);
        let fresh = fresh_codes(&list, &seen, now);
        assert_eq!(fresh.iter().map(|c| c.code.as_str()).collect::<Vec<_>>(), vec!["NEW"]);
    }

    #[tokio::test]
    #[ignore] // network: cargo test -- --ignored --nocapture
    async fn live_feed() {
        let http = reqwest::Client::builder().user_agent("chaldea-helper/0.1").build().unwrap();
        let list = fetch(&http, "https://nikke-api.pages.dev").await.unwrap();
        println!("{} codes, {} active", list.len(), list.iter().filter(|c| c.active).count());
    }
}
