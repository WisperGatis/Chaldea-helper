use anyhow::{bail, Context, Result};
use std::{env, path::PathBuf, time::Duration};

pub struct Config {
    pub token: String,
    pub channel_id: Option<u64>,
    pub dm_user_ids: Vec<u64>,
    pub blackmod_url: Option<String>,
    pub blackmod_regex: String,
    pub interval: Duration,
    pub atlas_check: bool,
    pub state_path: PathBuf,
    pub ping_role_id: Option<u64>,
    pub enable_commands: bool,
    pub anthropic_key: Option<String>,
    pub translate_model: String,
    pub translation_cache: PathBuf,
}

fn var(name: &str) -> Option<String> {
    env::var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

impl Config {
    pub fn from_env() -> Result<Self> {
        // Optional local .env file (git-ignored); real env vars win.
        if let Ok(text) = std::fs::read_to_string(".env") {
            for line in text.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                if let Some((k, v)) = line.split_once('=') {
                    if env::var_os(k.trim()).is_none() {
                        env::set_var(k.trim(), v.trim().trim_matches('"'));
                    }
                }
            }
        }

        let token = var("DISCORD_TOKEN").context("DISCORD_TOKEN is not set")?;
        let channel_id = var("DISCORD_CHANNEL_ID")
            .map(|v| v.parse().context("DISCORD_CHANNEL_ID must be a number"))
            .transpose()?;
        let dm_user_ids = var("DISCORD_DM_USER_IDS")
            .map(|v| v.split(',').map(|x| x.trim().parse().context("DISCORD_DM_USER_IDS must be comma-separated numbers")).collect::<Result<Vec<u64>>>())
            .transpose()?
            .unwrap_or_default();
        if channel_id.is_none() && dm_user_ids.is_empty() {
            bail!("Set DISCORD_CHANNEL_ID and/or DISCORD_DM_USER_IDS");
        }
        let hours: f64 = var("CHECK_INTERVAL_HOURS").unwrap_or_else(|| "3".into()).parse()
            .context("CHECK_INTERVAL_HOURS must be a number")?;
        if hours < 0.05 {
            bail!("CHECK_INTERVAL_HOURS too small (min 0.05)");
        }
        let atlas_check = var("ATLAS_CHECK").map(|v| v != "false" && v != "0").unwrap_or(true);
        let blackmod_url = var("BLACKMOD_URL");
        if blackmod_url.is_none() && !atlas_check {
            bail!("Nothing to watch: set BLACKMOD_URL and/or ATLAS_CHECK=true");
        }
        Ok(Self {
            token,
            channel_id,
            dm_user_ids,
            blackmod_url,
            blackmod_regex: var("BLACKMOD_VERSION_REGEX")
                .unwrap_or_else(|| r"[Vv]ersion[^0-9]{0,20}(\d+\.\d+\.\d+)".into()),
            interval: Duration::from_secs_f64(hours * 3600.0),
            atlas_check,
            state_path: var("STATE_PATH").unwrap_or_else(|| "state.json".into()).into(),
            enable_commands: var("ENABLE_COMMANDS").map(|v| v != "false" && v != "0").unwrap_or(true),
            anthropic_key: var("ANTHROPIC_API_KEY"),
            translate_model: var("TRANSLATE_MODEL").unwrap_or_else(|| "claude-haiku-5-5".into()),
            translation_cache: var("TRANSLATION_CACHE").unwrap_or_else(|| "translations.json".into()).into(),
            ping_role_id: var("PING_ROLE_ID").and_then(|v| v.parse().ok()),
        })
    }
}
