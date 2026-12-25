//! Per-server settings written by `/config`: which channel gets alerts and which games it follows.
//! Stored as JSON (`guilds.json`, next to `state.json`) keyed by guild id.
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{collections::{BTreeMap, BTreeSet}, path::{Path, PathBuf}};
use tokio::sync::Mutex;

/// Held while taking a snapshot and writing it. Saves share one temp file name per target, so two
/// at once would collide, and an older snapshot could replace a newer one.
pub static SAVE_LOCK: Mutex<()> = Mutex::const_new(());

/// Renames a file that couldn't be parsed, so the next save doesn't destroy what was in it.
pub async fn set_aside(path: &Path) {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".corrupt-{secs}"));
    match tokio::fs::rename(path, &name).await {
        Ok(()) => tracing::warn!("kept the unreadable file as {}", Path::new(&name).display()),
        Err(e) => tracing::warn!("could not set aside {}: {e}", path.display()),
    }
}

/// Games a server can follow: (key used in commands and saved JSON, label used in alerts).
/// Labels must match the `game` / `name` values sent by sources.rs, config.rs and events.rs.
pub const GAMES: [(&str, &str); 23] = [
    ("fgo", "FGO JP"),
    ("nikke", "NIKKE"),
    ("arknights", "Arknights"),
    ("genshin", "Genshin Impact"),
    ("hsr", "Honkai: Star Rail"),
    ("zzz", "Zenless Zone Zero"),
    ("hi3", "Honkai Impact 3rd"),
    ("morimens", "Morimens"),
    ("silverpalace", "Silver Palace"),
    ("wuwa", "Wuthering Waves"),
    ("limbus", "Limbus Company"),
    ("endfield", "Arknights: Endfield"),
    ("bluearchive", "Blue Archive"),
    ("azurlane", "Azur Lane"),
    ("nte", "Neverness to Everness"),
    ("r1999", "Reverse: 1999"),
    ("pgr", "Punishing: Gray Raven"),
    ("uma", "Umamusume"),
    ("gfl2", "Girls' Frontline 2"),
    ("ptn", "Path to Nowhere"),
    ("e7", "Epic Seven"),
    ("bd2", "Brown Dust 2"),
    ("gbf", "Granblue Fantasy"),
];

pub fn label_for_key(key: &str) -> Option<&'static str> {
    GAMES.iter().find(|(k, _)| *k == key).map(|(_, l)| *l)
}

pub fn key_for_label(label: &str) -> Option<&'static str> {
    GAMES.iter().find(|(_, l)| *l == label).map(|(k, _)| *k)
}

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub channel: Option<u64>,
    #[serde(default)]
    pub games: BTreeSet<String>,
    /// Games posted somewhere other than the alert channel: game key to channel.
    #[serde(default)]
    pub game_channels: BTreeMap<String, u64>,
    /// Role to mention in this server's alerts.
    #[serde(default)]
    pub ping_role: Option<u64>,
    /// Whether this server gets daily character birthdays.
    #[serde(default)]
    pub birthdays: bool,
    /// Channel for birthdays. The alert channel if unset.
    #[serde(default)]
    pub birthday_channel: Option<u64>,
}

impl Settings {
    /// Where this game's alerts go: its own channel if it has one, else the alert channel.
    pub fn channel_for(&self, key: &str) -> Option<u64> {
        self.game_channels.get(key).copied().or(self.channel)
    }

    /// Follows a game. `channel` is its own channel; `None` means the alert channel.
    pub fn track(&mut self, key: &str, channel: Option<u64>) {
        self.games.insert(key.to_string());
        match channel {
            Some(c) => self.game_channels.insert(key.to_string(), c),
            None => self.game_channels.remove(key),
        };
    }

    pub fn untrack(&mut self, key: &str) {
        self.games.remove(key);
        self.game_channels.remove(key);
    }
}

pub struct Store {
    path: PathBuf,
    servers: BTreeMap<u64, Settings>,
}

impl Store {
    /// Reads the saved settings. A missing or unreadable file means no server has configured anything yet.
    pub async fn load(path: PathBuf) -> Self {
        let servers = match tokio::fs::read(&path).await {
            Ok(b) => match serde_json::from_slice(&b) {
                Ok(v) => v,
                Err(e) => {
                    tracing::warn!("could not parse {}: {e}; starting with no server settings", path.display());
                    set_aside(&path).await;
                    BTreeMap::new()
                }
            },
            Err(_) => BTreeMap::new(),
        };
        Self { path, servers }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn get(&self, guild: u64) -> Settings {
        self.servers.get(&guild).cloned().unwrap_or_default()
    }

    pub fn update(&mut self, guild: u64, f: impl FnOnce(&mut Settings)) {
        f(self.servers.entry(guild).or_default());
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec_pretty(&self.servers)?)
    }

    /// Forgets servers not in `keep` (the bot was removed while offline). Returns true if anything changed.
    pub fn retain_servers(&mut self, keep: &[u64]) -> bool {
        let before = self.servers.len();
        self.servers.retain(|id, _| keep.contains(id));
        self.servers.len() != before
    }

    /// Forgets one server, e.g. after the bot was removed from it. Returns true if it had settings.
    pub fn remove(&mut self, guild: u64) -> bool {
        self.servers.remove(&guild).is_some()
    }

    /// Birthday channel of every server that turned birthdays on and follows the game.
    pub fn birthday_channels(&self, game_label: &str) -> Vec<u64> {
        let Some(key) = key_for_label(game_label) else { return Vec::new() };
        self.servers
            .values()
            .filter(|s| s.birthdays && s.games.contains(key))
            .filter_map(|s| s.birthday_channel.or_else(|| s.channel_for(key)))
            .collect()
    }

    /// (channel, ping role) of every server that follows the game with this label.
    /// Servers without a channel are skipped.
    pub fn destinations_for(&self, game_label: &str) -> Vec<(u64, Option<u64>)> {
        let Some(key) = key_for_label(game_label) else { return Vec::new() };
        self.servers
            .values()
            .filter(|s| s.games.contains(key))
            .filter_map(|s| s.channel_for(key).map(|c| (c, s.ping_role)))
            .collect()
    }
}

/// Writes to a temp file, then renames it over the target, so a crash never leaves a half-written file.
pub async fn write_file(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    tokio::fs::write(&tmp, bytes).await?;
    tokio::fs::rename(&tmp, path).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn birthdays_are_opt_in_and_can_use_their_own_channel() {
        let mut store = Store { path: PathBuf::from("unused.json"), servers: BTreeMap::new() };
        store.update(1, |s| { s.channel = Some(100); s.games.insert("uma".into()); });
        assert!(store.birthday_channels("Umamusume").is_empty());
        store.update(1, |s| s.birthdays = true);
        assert_eq!(store.birthday_channels("Umamusume"), vec![100]);
        store.update(1, |s| s.birthday_channel = Some(101));
        assert_eq!(store.birthday_channels("Umamusume"), vec![101]);
        assert!(store.birthday_channels("Blue Archive").is_empty());
    }

    #[test]
    fn a_game_can_have_its_own_channel() {
        let mut store = Store { path: PathBuf::from("unused.json"), servers: BTreeMap::new() };
        store.update(1, |s| { s.channel = Some(100); s.track("fgo", None); s.track("nikke", Some(200)); });
        assert_eq!(store.destinations_for("FGO JP"), vec![(100, None)]);
        assert_eq!(store.destinations_for("NIKKE"), vec![(200, None)]);
        // Birthdays follow the game's channel, unless birthdays have their own.
        store.update(1, |s| s.birthdays = true);
        assert_eq!(store.birthday_channels("NIKKE"), vec![200]);
        store.update(1, |s| s.birthday_channel = Some(300));
        assert_eq!(store.birthday_channels("NIKKE"), vec![300]);
        // Tracking again without a channel goes back to the alert channel.
        store.update(1, |s| s.track("nikke", None));
        assert_eq!(store.destinations_for("NIKKE"), vec![(100, None)]);
        store.update(1, |s| { s.track("nikke", Some(200)); s.untrack("nikke"); });
        assert!(store.get(1).game_channels.is_empty());
        // A game channel works without an alert channel.
        store.update(2, |s| s.track("uma", Some(400)));
        assert_eq!(store.destinations_for("Umamusume"), vec![(400, None)]);
    }

    #[test]
    fn routes_alerts_only_to_servers_following_the_game() {
        let mut store = Store { path: PathBuf::from("unused.json"), servers: BTreeMap::new() };
        store.update(1, |s| { s.channel = Some(100); s.games.insert("fgo".into()); });
        store.update(2, |s| { s.channel = Some(200); s.games.insert("nikke".into()); });
        store.update(3, |s| { s.games.insert("fgo".into()); }); // no channel set
        assert_eq!(store.destinations_for("FGO JP"), vec![(100, None)]);
        assert_eq!(store.destinations_for("NIKKE"), vec![(200, None)]);
        assert!(store.destinations_for("Unknown").is_empty());
        store.update(2, |s| s.ping_role = Some(555));
        assert_eq!(store.destinations_for("NIKKE"), vec![(200, Some(555))]);
        assert!(store.remove(2));
        assert!(store.destinations_for("NIKKE").is_empty());
        // Servers 1 and 3 remain, so keeping exactly those changes nothing.
        assert!(!store.retain_servers(&[1, 3]));
        assert!(store.retain_servers(&[1]));
    }
}
