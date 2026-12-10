//! Maintenance and banner alerts from HoYoLAB's official Notices feed (Genshin Impact, Honkai: Star Rail,
//! Zenless Zone Zero, Honkai Impact 3rd) and from Morimens' Steam announcements.
//!
//! A new post alerts when its title mentions maintenance, a warp (HSR's banner posts are titled
//! "Event Warp: Phase I/II") or a banner. Each game can add its own banner words: ZZZ calls its banners
//! "Channels" and "Signal Search". The first fetch for a game only records what is
//! already there, so a restart doesn't spam. Seen post links are kept in `notices.json`, next to
//! `state.json`. A post is marked seen only after its alert is delivered, so a failed send is retried.
use crate::{events::now, notify::Dest, patchnotes};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serenity::builder::{CreateEmbed, CreateEmbedFooter};
use std::{collections::BTreeMap, path::Path};
use tracing::{error, warn};

/// Only posts this recent alert. Older unseen posts (for example after `notices.json` is lost) are marked silently.
const MAX_AGE: i64 = 7 * 86_400;
/// Seen links kept per game. HoYoLAB's feed returns 30 posts, so this is well above what the feed can show.
const KEEP: usize = 200;
/// Lowercase title words that make a post worth an alert, for every game.
const KEYWORDS: [&str; 3] = ["maintenance", "warp", "banner"];

/// Where a game's official posts come from.
#[derive(Clone, Copy)]
pub enum Feed {
    /// HoYoLAB `gids` value.
    Hoyolab(u32),
    /// Steam app id.
    Steam(u32),
}

/// Games with notice alerts: (key, label used in alerts, feed, extra lowercase title words).
/// Labels must match `guilds::GAMES`, which is how each server's channel is picked.
/// The HoYoLAB ids were checked against the live feed: 1 = Honkai Impact 3rd, 2 = Genshin Impact,
/// 6 = Honkai: Star Rail, 8 = Zenless Zone Zero.
pub const GAMES: [(&str, &str, Feed, &[&str]); 5] = [
    ("genshin", "Genshin Impact", Feed::Hoyolab(2), &[]),
    ("hsr", "Honkai: Star Rail", Feed::Hoyolab(6), &[]),
    ("zzz", "Zenless Zone Zero", Feed::Hoyolab(8), &["channel", "signal search"]),
    ("hi3", "Honkai Impact 3rd", Feed::Hoyolab(1), &[]),
    ("morimens", "Morimens", Feed::Steam(crate::morimens::STEAM_APP), &["new awakener"]),
];

/// On-disk record: per game key, the post links already handled.
#[derive(Default, Serialize, Deserialize)]
pub struct NoticeCache {
    #[serde(default)]
    pub games: BTreeMap<String, Vec<String>>,
}

impl NoticeCache {
    /// Reads `notices.json`. A missing or unreadable file gives an empty cache, which re-baselines.
    pub async fn load(path: &Path) -> Self {
        match tokio::fs::read(path).await {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    /// Writes the cache atomically (temp file, then rename over the original).
    async fn save(&self, path: &Path) -> Result<()> {
        let tmp = path.with_extension("tmp");
        tokio::fs::write(&tmp, serde_json::to_vec_pretty(self)?).await?;
        tokio::fs::rename(&tmp, path).await?;
        Ok(())
    }
}

/// True when a post title is one we alert on: a shared keyword, or one of the game's own extra words.
fn is_alert_title(title: &str, extra: &[&str]) -> bool {
    let lower = title.to_lowercase();
    KEYWORDS.iter().chain(extra).any(|k| lower.contains(k))
}

/// Checks every game's notices once and alerts on new relevant posts. Errors are logged and retried on the next tick.
pub async fn tick(http: &reqwest::Client, dest: &Dest, cache: &mut NoticeCache, path: &Path) {
    let now = now();
    let mut dirty = false;

    for &(key, label, feed, extra) in &GAMES {
        let result = match feed {
            Feed::Hoyolab(gid) => patchnotes::hoyolab(http, gid).await,
            Feed::Steam(app) => patchnotes::steam(http, app).await,
        };
        crate::health::record(&format!("Notices: {label}"), &result);
        let posts = match result {
            Ok(p) => p,
            Err(e) => {
                warn!("{label} notices fetch failed, will retry: {e}");
                continue;
            }
        };

        // First time for this game: record the feed as seen and send nothing.
        if !cache.games.contains_key(key) {
            cache.games.insert(key.to_string(), posts.iter().map(|p| p.url.clone()).collect());
            dirty = true;
            continue;
        }
        let seen = cache.games.get_mut(key).expect("checked above");

        // The feed is newest first. Walk it oldest first so alerts arrive in order.
        for p in posts.iter().rev() {
            if seen.contains(&p.url) {
                continue;
            }
            if is_alert_title(&p.title, extra) && now - p.time <= MAX_AGE {
                let embed = alert_embed(label, feed, p);
                if let Err(e) = dest.send(label, embed).await {
                    // Stop here and keep this post unseen, so it is retried on the next tick.
                    error!("{label} notice alert failed, will retry: {e:#}");
                    break;
                }
            }
            seen.push(p.url.clone());
            dirty = true;
        }
        if seen.len() > KEEP {
            let drop = seen.len() - KEEP;
            seen.drain(..drop);
        }
    }

    if dirty {
        if let Err(e) = cache.save(path).await {
            error!("could not save notices.json: {e:#}");
        }
    }
}

fn alert_embed(label: &str, feed: Feed, p: &patchnotes::Post) -> CreateEmbed {
    let body = if p.body.trim().is_empty() {
        "Open the notice for details.".to_string()
    } else {
        patchnotes::truncate(&p.body, 1500)
    };
    CreateEmbed::new()
        .title(patchnotes::truncate(&format!("{label}: {}", p.title), 250))
        .url(&p.url)
        .description(body)
        .colour(0x5BC0EB)
        .footer(CreateEmbedFooter::new(match feed {
            Feed::Hoyolab(_) => "HoYoLAB official notice",
            Feed::Steam(_) => "Official Steam announcement",
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alerts_only_on_maintenance_and_banner_titles() {
        assert!(is_alert_title("Version 7.2 Update Maintenance Preview", &[]));
        assert!(is_alert_title("Version 4.7 Event Warp: Phase I", &[]));
        assert!(is_alert_title("Limited Banner Update", &[]));
        assert!(!is_alert_title("Wishpower UP! Down with Voracity!", &[]));
        assert!(!is_alert_title("Beware of Phishing Websites", &[]));
        assert!(!is_alert_title("Version 4.7 Store Update", &[]));
    }

    #[test]
    fn zzz_channels_and_signal_search_alert() {
        let zzz = GAMES.iter().find(|g| g.0 == "zzz").unwrap().3;
        assert!(is_alert_title("V3.4 Limited-Time Channels", zzz));
        assert!(is_alert_title("Signal Search Revamp", zzz));
        assert!(!is_alert_title("V3.4 Limited-Time Channels", &[]));
        assert!(!is_alert_title("\"Speak Your Mind Tea Party!\" Event Details", zzz));
    }

    #[test]
    fn keys_and_labels_are_unique_and_match_guilds() {
        let mut keys: Vec<_> = GAMES.iter().map(|g| g.0).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), GAMES.len());
        for (_, label, _, _) in GAMES {
            assert!(crate::guilds::GAMES.iter().any(|(_, l)| *l == label), "{label} missing from guilds::GAMES");
        }
    }
}
