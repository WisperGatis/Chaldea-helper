use anyhow::{bail, Context, Result};
use std::{env, path::PathBuf, time::Duration};

/// Event-alert games when `EVENT_GAMES` isn't set. Every key must be in `events::GAMES`.
const DEFAULT_EVENT_GAMES: &str = "fgo,arknights,morimens,genshin,hsr,wuwa,limbus,endfield,bluearchive,azurlane,nikke";

/// One game's daily reset: when it happens and what to tell players to do.
#[derive(Clone)]
pub struct ResetGame {
    pub name: &'static str,
    pub secs: u64, // seconds after 00:00 UTC
    pub checklist: &'static str,
}

/// Reads an "HH:MM" UTC time from env var `name` (or `default`) and returns it as seconds
/// since midnight UTC. Rejects anything that isn't a real time of day.
fn hhmm(name: &str, default: &str) -> Result<u64> {
    let v = var(name).unwrap_or_else(|| default.into());
    let (h, m) = v.split_once(':').with_context(|| format!("{name} must look like HH:MM (UTC)"))?;
    let (h, m): (u64, u64) = (h.parse()?, m.parse()?);
    if h > 23 || m > 59 {
        bail!("{name} must be a valid HH:MM time");
    }
    Ok(h * 3600 + m * 60)
}

/// One game watched through its App Store listing (version changes only).
/// Env vars are `<env>_CHECK`, `<env>_BUNDLE_ID` and `<env>_STORE_COUNTRY`.
pub struct StoreWatch {
    pub check: bool,
    pub game: &'static str,
    pub source: &'static str,
    pub bundle_id: String,
    pub country: String,
}

/// App Store games beyond the original ones: (env prefix, alert label, state key, default bundle id, default country).
/// Labels must match the `GAMES` labels in guilds.rs.
const STORE_WATCHES: [(&str, &str, &str, &str, &str); 9] = [
    ("NTE", "Neverness to Everness", "Neverness to Everness (App Store)", "com.hottagames.nte", "us"),
    ("R1999", "Reverse: 1999", "Reverse: 1999 (App Store)", "com.bluepoch.m.en.reverse1999.ios", "us"),
    ("PGR", "Punishing: Gray Raven", "Punishing: Gray Raven (App Store)", "com.kurogame.punishing.grayraven.en", "us"),
    ("UMA", "Umamusume", "Umamusume: Pretty Derby (App Store)", "com.cygames.umamusume", "us"),
    ("GFL2", "Girls' Frontline 2", "Girls' Frontline 2 (App Store)", "com.Sunborn.SnqxExilium.Glo", "us"),
    ("PTN", "Path to Nowhere", "Path to Nowhere (App Store)", "com.zy.wqmt.global", "us"),
    ("E7", "Epic Seven", "Epic Seven (App Store)", "com.stove.epic7.ios", "us"),
    ("BD2", "Brown Dust 2", "Brown Dust 2 (App Store)", "com.neowizgames.game.browndust2ios", "us"),
    ("GBF", "Granblue Fantasy", "Granblue Fantasy (App Store JP)", "jp.co.cygames.gbf", "jp"),
];

/// Every setting the bot needs, read once at startup. Fields are grouped roughly as:
/// NIKKE/update checks, then one `*_api` base URL per game for /commands, then Discord
/// destinations, then reset reminders and misc.
pub struct Config {
    pub nikke_check: bool,
    /// Announce new NIKKE redeem codes from the BlablaLink feed.
    pub nikke_codes: bool,
    pub game_codes: bool,
    pub nikke_api: String,
    pub schaledb_url: String,
    pub zzz_api: String,
    pub bd2_api: String,
    pub genshin_api: String,
    pub hi3_api: String,
    pub hsr_api: String,
    pub wuwa_api: String,
    pub arknights_api: String,
    pub arknights_img: String,
    pub endfield_api: String,
    pub azurlane_api: String,
    pub nte_api: String,
    pub silver_palace_data_url: String,
    pub limbus_api: String,
    pub r1999_api: String,
    pub pgr_api: String,
    pub uma_api: String,
    pub gfl2_api: String,
    pub e7_api: String,
    pub gbf_api: String,
    pub nikke_bundle_id: String,
    pub morimens_check: bool,
    pub morimens_bundle_id: String,
    pub morimens_country: String,
    pub silver_palace_check: bool,
    pub silver_palace_bundle_id: String,
    pub silver_palace_country: String,
    pub store_watches: Vec<StoreWatch>,
    pub nikke_country: String,
    pub reset_games: Vec<ResetGame>,
    pub reset_warn_minutes: u64,
    pub token: String,
    pub channel_id: Option<u64>,
    pub dm_user_ids: Vec<u64>,
    pub fgo_check: bool,
    pub fgo_bundle_id: String,
    pub fgo_country: String,
    pub interval: Duration,
    pub atlas_check: bool,
    /// Start and ending-soon alerts for dated events (`events.rs`).
    pub event_alerts: bool,
    /// Games with event alerts, by key from `events::GAMES` (for example "fgo", "arknights").
    pub event_games: Vec<String>,
    /// Maintenance and banner alerts from HoYoLAB notices for Genshin, HSR, ZZZ and HI3 (`notices.rs`).
    pub notice_alerts: bool,
    pub state_path: PathBuf,
    pub ping_role_id: Option<u64>,
    pub enable_commands: bool,
}

/// Reads an env var, treating empty or whitespace-only values the same as unset.
fn var(name: &str) -> Option<String> {
    env::var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

impl Config {
    /// Builds the config from `.env` (if present) and the process environment.
    pub fn from_env() -> Result<Self> {
        // Optional local .env file (git-ignored); real env vars win.
        // This is a minimal parser: KEY=VALUE per line, '#' starts a comment line,
        // and surrounding double quotes on the value are stripped. Nothing fancier.
        if let Ok(text) = std::fs::read_to_string(".env") {
            for line in text.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                if let Some((k, v)) = line.split_once('=') {
                    // Only set the variable if the real environment doesn't already have it.
                    if env::var_os(k.trim()).is_none() {
                        env::set_var(k.trim(), v.trim().trim_matches('"'));
                    }
                }
            }
        }

        // The bot token is the one setting with no default: without it nothing can start.
        let token = var("DISCORD_TOKEN").context("DISCORD_TOKEN is not set")?;
        let channel_id = var("DISCORD_CHANNEL_ID")
            .map(|v| v.parse().context("DISCORD_CHANNEL_ID must be a number"))
            .transpose()?;
        let dm_user_ids = var("DISCORD_DM_USER_IDS")
            .map(|v| v.split(',').map(|x| x.trim().parse().context("DISCORD_DM_USER_IDS must be comma-separated numbers")).collect::<Result<Vec<u64>>>())
            .transpose()?
            .unwrap_or_default();
        let hours: f64 = var("CHECK_INTERVAL_HOURS").unwrap_or_else(|| "3".into()).parse()
            .context("CHECK_INTERVAL_HOURS must be a number")?;
        if hours < 0.05 {
            bail!("CHECK_INTERVAL_HOURS too small (min 0.05)");
        }
        // On/off switches. Anything except "false" or "0" counts as on. Missing means on.
        let atlas_check = var("ATLAS_CHECK").map(|v| v != "false" && v != "0").unwrap_or(true);
        // FGO_EVENTS is the older name for the same switch, so it still works.
        let event_alerts = var("EVENT_ALERTS").or_else(|| var("FGO_EVENTS")).map(|v| v != "false" && v != "0").unwrap_or(true);
        let notice_alerts = var("NOTICE_ALERTS").map(|v| v != "false" && v != "0").unwrap_or(true);
        let fgo_check = var("FGO_CHECK").map(|v| v != "false" && v != "0").unwrap_or(true);
        let nikke_check = var("NIKKE_CHECK").map(|v| v != "false" && v != "0").unwrap_or(true);
        let morimens_check = var("MORIMENS_CHECK").map(|v| v != "false" && v != "0").unwrap_or(true);
        // Refuse to start with nothing to watch, since the poller would do nothing useful.
        let silver_palace_check = var("SILVER_PALACE_CHECK").map(|v| v != "false" && v != "0").unwrap_or(true);
        let store_watches: Vec<StoreWatch> = STORE_WATCHES
            .iter()
            .map(|&(env, game, source, bundle, country)| StoreWatch {
                check: var(&format!("{env}_CHECK")).map(|v| v != "false" && v != "0").unwrap_or(true),
                game,
                source,
                bundle_id: var(&format!("{env}_BUNDLE_ID")).unwrap_or_else(|| bundle.into()),
                country: var(&format!("{env}_STORE_COUNTRY")).unwrap_or_else(|| country.into()),
            })
            .collect();
        let any_store = store_watches.iter().any(|w| w.check);
        if !fgo_check && !atlas_check && !nikke_check && !morimens_check && !silver_palace_check && !any_store {
            bail!("Nothing to watch: set FGO_CHECK=true, ATLAS_CHECK=true, NIKKE_CHECK=true, MORIMENS_CHECK=true, SILVER_PALACE_CHECK=true or one of the store games' *_CHECK=true");
        }
        // Build the list of daily-reset games. Each one's time can be moved with its own env var.
        let mut reset_games = Vec::new();
        if var("RESET_REMINDERS").map(|v| v != "false" && v != "0").unwrap_or(true) {
            let want = var("RESET_GAMES").unwrap_or_else(|| "fgo,nikke,morimens".into()).to_lowercase();
            for g in want.split(',').map(str::trim) {
                match g {
                    // FGO JP: 04:00 JST = 19:00 UTC
                    "fgo" => reset_games.push(ResetGame { name: "FGO JP", secs: hhmm("FGO_RESET_UTC", "19:00")?,
                        checklist: "• Login bonus\n• Daily quests & free AP\n• Friend Point summon" }),
                    // NIKKE global: 19:00 UTC (20:00 CET / 21:00 CEST), override with NIKKE_RESET_UTC if it ever changes
                    "nikke" => reset_games.push(ResetGame { name: "NIKKE", secs: hhmm("NIKKE_RESET_UTC", "19:00")?,
                        checklist: "• Daily login & missions\n• Outpost rewards\n• Free shop items & arena attempts" }),
                    // Morimens: 09:00 server time (UTC+8) = 01:00 UTC
                    "morimens" => reset_games.push(ResetGame { name: "Morimens", secs: hhmm("MORIMENS_RESET_UTC", "01:00")?,
                        checklist: "• Daily login & missions\n• Spend your stamina\n• Free shop items" }),
                    "" => {}
                    other => bail!("unknown game '{other}' in RESET_GAMES (use fgo,nikke,morimens)"),
                }
            }
        }
        // Games with event alerts. Each key must be one that events.rs can fetch.
        let mut event_games = Vec::new();
        for g in var("EVENT_GAMES").unwrap_or_else(|| DEFAULT_EVENT_GAMES.into()).to_lowercase().split(',').map(str::trim) {
            if g.is_empty() {
                continue;
            }
            if !crate::events::GAMES.iter().any(|(k, _, _)| *k == g) {
                let keys: Vec<&str> = crate::events::GAMES.iter().map(|(k, _, _)| *k).collect();
                bail!("unknown game '{g}' in EVENT_GAMES (use {})", keys.join(","));
            }
            event_games.push(g.to_string());
        }
        // Assemble the final struct. The `*_api` URLs below all follow one pattern: take the
        // env override or the built-in default, then strip any trailing '/' so later code can
        // append paths with a simple "{base}/path". Hi3 is the one exception: it uses a
        // constant from hi3.rs and skips the trim.
        Ok(Self {
            token,
            channel_id,
            dm_user_ids,
            fgo_check,
            fgo_bundle_id: var("FGO_BUNDLE_ID").unwrap_or_else(|| "com.aniplex.fategrandorder".into()),
            fgo_country: var("FGO_STORE_COUNTRY").unwrap_or_else(|| "jp".into()),
            // CHECK_INTERVAL_HOURS may be fractional (e.g. 0.5); convert to a Duration.
            interval: Duration::from_secs_f64(hours * 3600.0),
            atlas_check,
            event_alerts,
            event_games,
            notice_alerts,
            // Where state.json lives. The Docker image points this at /data.
            state_path: var("STATE_PATH").unwrap_or_else(|| "state.json".into()).into(),
            nikke_check,
            morimens_check,
            morimens_bundle_id: var("MORIMENS_BUNDLE_ID").unwrap_or_else(|| "com.qookkagames.z1.hk".into()),
            morimens_country: var("MORIMENS_STORE_COUNTRY").unwrap_or_else(|| "us".into()),
            silver_palace_check,
            silver_palace_bundle_id: var("SILVER_PALACE_BUNDLE_ID").unwrap_or_else(|| "com.elementagames.silverpalace.apple".into()),
            silver_palace_country: var("SILVER_PALACE_STORE_COUNTRY").unwrap_or_else(|| "us".into()),
            store_watches,
            nikke_codes: var("NIKKE_CODES").map(|v| v != "false" && v != "0").unwrap_or(true),
            game_codes: var("GAME_CODES").map(|v| v != "false" && v != "0").unwrap_or(true),
            nikke_api: var("NIKKE_API_URL").unwrap_or_else(|| "https://nikke-api.pages.dev".into()).trim_end_matches('/').to_string(),
            schaledb_url: var("SCHALEDB_URL").unwrap_or_else(|| "https://schaledb.com".into()).trim_end_matches('/').to_string(),
            zzz_api: var("ZZZ_API_URL").unwrap_or_else(|| "https://static.nanoka.cc".into()).trim_end_matches('/').to_string(),
            bd2_api: var("BD2_API_URL").unwrap_or_else(|| "https://api.dotgg.gg".into()).trim_end_matches('/').to_string(),
            genshin_api: var("GENSHIN_API_URL").unwrap_or_else(|| "https://static.nanoka.cc".into()).trim_end_matches('/').to_string(),
            hi3_api: var("HI3_API_URL").unwrap_or_else(|| crate::hi3::DEFAULT_API.into()),
            hsr_api: var("HSR_API_URL").unwrap_or_else(|| "https://static.nanoka.cc".into()).trim_end_matches('/').to_string(),
            wuwa_api: var("WUWA_API_URL").unwrap_or_else(|| "https://static.nanoka.cc".into()).trim_end_matches('/').to_string(),
            arknights_api: var("ARKNIGHTS_API_URL")
                .unwrap_or_else(|| "https://raw.githubusercontent.com/ArknightsAssets/ArknightsGamedata/master/en/gamedata/excel".into())
                .trim_end_matches('/')
                .to_string(),
            arknights_img: var("ARKNIGHTS_IMG_URL")
                .unwrap_or_else(|| "https://raw.githubusercontent.com/yuanyan3060/ArknightsGameResource/main".into())
                .trim_end_matches('/')
                .to_string(),
            endfield_api: var("ENDFIELD_API_URL").unwrap_or_else(|| "https://api.dotgg.gg".into()).trim_end_matches('/').to_string(),
            azurlane_api: var("AZURLANE_API_URL")
                .unwrap_or_else(|| "https://raw.githubusercontent.com/AzurAPI/azurapi-js-setup/master".into())
                .trim_end_matches('/')
                .to_string(),
            nte_api: var("NTE_API_URL").unwrap_or_else(|| "https://static.nanoka.cc".into()).trim_end_matches('/').to_string(),
            silver_palace_data_url: var("SILVER_PALACE_DATA_URL").unwrap_or_else(|| "https://raw.githubusercontent.com/mc-ctrl/SilverPalaceWiki/main".into()).trim_end_matches('/').to_string(),
            limbus_api: var("LIMBUS_API_URL").unwrap_or_else(|| "https://limbuscompany.wiki.gg/api.php".into()),
            r1999_api: var("R1999_API_URL").unwrap_or_else(|| "https://reverse1999.fandom.com/api.php".into()),
            pgr_api: var("PGR_API_URL").unwrap_or_else(|| "https://punishing-gray-raven.fandom.com/api.php".into()),
            uma_api: var("UMA_API_URL").unwrap_or_else(|| "https://api.dotgg.gg".into()).trim_end_matches('/').to_string(),
            gfl2_api: var("GFL2_API_URL").unwrap_or_else(|| "https://gfl2.help".into()).trim_end_matches('/').to_string(),
            e7_api: var("E7_API_URL").unwrap_or_else(|| "https://epic7db.com".into()).trim_end_matches('/').to_string(),
            gbf_api: var("GBF_API_URL").unwrap_or_else(|| "https://api.granblue.team/v1".into()).trim_end_matches('/').to_string(),
            nikke_bundle_id: var("NIKKE_BUNDLE_ID").unwrap_or_else(|| "com.proximabeta.nikke".into()),
            nikke_country: var("NIKKE_STORE_COUNTRY").unwrap_or_else(|| "us".into()),
            reset_games,
            // 0 disables the "resets soon" heads-up. Otherwise it's minutes before reset.
            reset_warn_minutes: var("RESET_WARN_MINUTES").map(|v| v.parse()).transpose().context("RESET_WARN_MINUTES must be a number")?.unwrap_or(0),
            enable_commands: var("ENABLE_COMMANDS").map(|v| v != "false" && v != "0").unwrap_or(true),
            ping_role_id: var("PING_ROLE_ID").and_then(|v| v.parse().ok()),
        })
    }
}
