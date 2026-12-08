//! Health of the bot's background data sources, shown by `/status`.
//!
//! Each fetch site calls `record` with its result. The registry is in memory, so it starts empty
//! after a restart and fills in as each source is next checked. Nothing here is persisted.
use crate::events::now;
use serenity::builder::CreateEmbed;
use std::{collections::BTreeMap, fmt::Display, sync::LazyLock, sync::Mutex};

/// What the bot last saw from one source.
#[derive(Clone, Default)]
pub struct Entry {
    /// Unix time of the last successful fetch.
    pub last_ok: Option<i64>,
    /// Unix time and message of the last failed fetch.
    pub last_err: Option<(i64, String)>,
    /// Failures since the last success.
    pub failures_in_row: u32,
}

static SOURCES: LazyLock<Mutex<BTreeMap<String, Entry>>> = LazyLock::new(|| Mutex::new(BTreeMap::new()));
static STARTED: LazyLock<i64> = LazyLock::new(now);

/// Records one fetch result for `name`. Call it right after the fetch, before the result is used.
pub fn record<T, E: Display>(name: &str, result: &Result<T, E>) {
    let mut map = SOURCES.lock().unwrap_or_else(|p| p.into_inner());
    let e = map.entry(name.to_string()).or_default();
    match result {
        Ok(_) => {
            e.last_ok = Some(now());
            e.failures_in_row = 0;
        }
        Err(err) => {
            // Keep the message short: Discord fields are small, and long errors add noise.
            let msg: String = err.to_string().chars().take(160).collect();
            e.last_err = Some((now(), msg));
            e.failures_in_row += 1;
        }
    }
}

/// Starts the uptime clock. Called once at startup so the uptime is right even before the first check.
pub fn init() {
    let _ = *STARTED;
}

/// A copy of every recorded source, sorted by name.
pub fn snapshot() -> Vec<(String, Entry)> {
    SOURCES.lock().unwrap_or_else(|p| p.into_inner()).iter().map(|(k, v)| (k.clone(), v.clone())).collect()
}

/// Builds the `/status` reply: one field per source, a colour for overall health, and the uptime.
pub fn embed() -> CreateEmbed {
    let sources = snapshot();
    let failing = sources.iter().filter(|(_, e)| e.failures_in_row >= 3).count();
    let colour = if sources.is_empty() {
        0x95A5A6 // grey: nothing has been checked yet
    } else if failing == 0 {
        0x2ECC71 // green
    } else {
        0xE74C3C // red
    };

    let mut embed = CreateEmbed::new()
        .title("Bot status")
        .colour(colour)
        .description(format!("Started <t:{}:R>. Sources below were last checked by the poller or on command.", *STARTED));
    if sources.is_empty() {
        embed = embed.field("No checks yet", "The poller records each source on its first check after startup.", false);
    }
    for (name, e) in sources {
        let ok = match e.last_ok {
            Some(t) => format!("✅ last success <t:{t}:R>"),
            None => "⚪ no success yet".to_string(),
        };
        let mut value = ok;
        if e.failures_in_row > 0 {
            let (t, msg) = e.last_err.clone().unwrap_or((0, String::new()));
            value.push_str(&format!(
                "\n⚠️ failed {} time{} in a row, last <t:{t}:R>: {msg}",
                e.failures_in_row,
                if e.failures_in_row == 1 { "" } else { "s" }
            ));
        }
        embed = embed.field(name, value, false);
    }
    embed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_failures_and_resets_on_success() {
        record("test source", &Err::<(), _>("boom"));
        record("test source", &Err::<(), _>("boom again"));
        let e = snapshot().into_iter().find(|(n, _)| n == "test source").unwrap().1;
        assert_eq!(e.failures_in_row, 2);
        assert!(e.last_err.unwrap().1.contains("boom again"));
        record("test source", &Ok::<_, String>(1));
        let e = snapshot().into_iter().find(|(n, _)| n == "test source").unwrap().1;
        assert_eq!(e.failures_in_row, 0);
        assert!(e.last_ok.is_some());
    }
}
