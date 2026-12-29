mod arknights;
mod banners;
mod birthdays;
mod atlas;
mod azurlane;
mod bd2;
mod bluearchive;
mod commands;
mod config;
mod describe;
mod e7;
mod endfield;
mod events;
mod notices;
mod gbf;
mod health;
mod genshin;
mod guilds;
mod gfl2;
mod hi3;
mod codes;
mod detective;
mod hsr;
mod limbus;
mod materials;
mod morimens;
mod nikke;
mod notify;
mod patchnotes;
mod nte;
mod pgr;
mod pity;
mod ptn;
mod revenue;
mod silverpalace;
mod r1999;
mod reset;
mod search;
mod sources;
mod state;
mod tierlist;
mod today;
mod umamusume;
mod userspace;
mod watch;
mod wuwa;
mod zzz;

use anyhow::Result;
use config::Config;
use serenity::builder::{CreateEmbed, CreateEmbedFooter};
use sources::Observation;
use state::State;
use std::{sync::{Arc, RwLock}, time::Duration};
use tracing::{error, info, warn};

/// Entry point. Starts the background jobs, then (optionally) the Discord slash-command
/// gateway, and waits for Ctrl+C / SIGTERM before shutting everything down.
#[tokio::main]
async fn main() -> Result<()> {
    // Log level comes from RUST_LOG if set, otherwise "info".
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    // Config reads env vars (and .env) once here; everything else gets it through Arc.
    let cfg = Arc::new(Config::from_env()?);
    health::init();
    // One shared HTTP client (with our User-Agent and timeout) for all the background tasks.
    let http = sources::client()?;

    // Two always-on jobs: the update poller and the daily-reset reminders.
    // Per-server settings from /config, shared by the alert senders and the command handler.
    let guilds = Arc::new(RwLock::new(guilds::Store::load(cfg.state_path.with_file_name("guilds.json")).await));
    let dest = Arc::new(notify::Dest::new(&cfg, guilds.clone()));
    let watches = Arc::new(tokio::sync::Mutex::new(watch::Store::load(&cfg.state_path.with_file_name("watches.json")).await));
    // Redeem codes: remembered in codes.json so each code is announced once.
    let codes = Arc::new(RwLock::new(codes::CodeStore::load(cfg.state_path.with_file_name("codes.json")).await));
    if cfg.nikke_codes || cfg.game_codes {
        tokio::spawn(codes::run(cfg.clone(), http.clone(), dest.clone(), codes.clone()));
    }
    let poller = tokio::spawn(poll_loop(cfg.clone(), http.clone(), dest.clone(), watches.clone()));
    let resets = tokio::spawn(reset::run(cfg.clone(), dest.clone()));

    // The /slash-command bot only runs when ENABLE_COMMANDS is on. Each game gets its own
    // in-memory index: an empty container here, filled by a refresh_* task spawned below.
    // The Arc<RwLock<..>> is shared between the refresher (writer) and the command handler (reader).
    if cfg.enable_commands {
        let servants = Arc::new(RwLock::new(Vec::new()));
        tokio::spawn(refresh_servants(http.clone(), servants.clone()));
        let nikkes = Arc::new(RwLock::new(Vec::new()));
        tokio::spawn(refresh_nikkes(http.clone(), cfg.nikke_api.clone(), nikkes.clone()));
        let students = Arc::new(RwLock::new(Vec::new()));
        tokio::spawn(refresh_students(http.clone(), cfg.schaledb_url.clone(), students.clone()));
        let zzz = Arc::new(RwLock::new(zzz::ZzzIndex::default()));
        tokio::spawn(refresh_agents(http.clone(), cfg.zzz_api.clone(), zzz.clone()));
        let bd2 = Arc::new(RwLock::new(Vec::new()));
        tokio::spawn(refresh_bd2(http.clone(), cfg.bd2_api.clone(), bd2.clone()));
        let genshin = Arc::new(RwLock::new(genshin::GenshinIndex::default()));
        tokio::spawn(refresh_genshin(http.clone(), cfg.genshin_api.clone(), genshin.clone()));
        let hi3 = Arc::new(RwLock::new(hi3::Hi3Index::default()));
        tokio::spawn(refresh_hi3(http.clone(), cfg.hi3_api.clone(), hi3.clone()));
        let hsr = Arc::new(RwLock::new(hsr::HsrIndex::default()));
        tokio::spawn(refresh_hsr(http.clone(), cfg.hsr_api.clone(), hsr.clone()));
        let wuwa = Arc::new(RwLock::new(wuwa::WuwaIndex::default()));
        tokio::spawn(refresh_wuwa(http.clone(), cfg.wuwa_api.clone(), wuwa.clone()));
        let arknights = Arc::new(RwLock::new(Vec::new()));
        tokio::spawn(refresh_arknights(http.clone(), cfg.arknights_api.clone(), cfg.arknights_img.clone(), arknights.clone()));
        let endfield = Arc::new(RwLock::new(endfield::EndfieldIndex::default()));
        tokio::spawn(refresh_endfield(http.clone(), cfg.endfield_api.clone(), endfield.clone()));
        let azurlane = Arc::new(RwLock::new(azurlane::AzurLaneIndex::default()));
        tokio::spawn(refresh_azurlane(http.clone(), cfg.azurlane_api.clone(), azurlane.clone()));
        let nte = Arc::new(RwLock::new(nte::NteIndex::default()));
        tokio::spawn(refresh_nte(http.clone(), cfg.nte_api.clone(), nte.clone()));
        let detectives = Arc::new(RwLock::new(detective::DetectiveIndex::default()));
        tokio::spawn(refresh_detectives(http.clone(), cfg.silver_palace_data_url.clone(), detectives.clone()));
        let limbus = Arc::new(RwLock::new(limbus::LimbusIndex::default()));
        tokio::spawn(refresh_limbus(http.clone(), cfg.limbus_api.clone(), limbus.clone()));
        let r1999 = Arc::new(RwLock::new(r1999::R1999Index::default()));
        tokio::spawn(refresh_r1999(http.clone(), cfg.r1999_api.clone(), r1999.clone()));
        let ptn = Arc::new(RwLock::new(Vec::new()));
        tokio::spawn(refresh_ptn(http.clone(), ptn.clone()));
        let pgr = Arc::new(RwLock::new(pgr::PgrIndex::default()));
        tokio::spawn(refresh_pgr(http.clone(), cfg.pgr_api.clone(), pgr.clone()));
        let uma = Arc::new(RwLock::new(umamusume::UmaIndex::default()));
        tokio::spawn(refresh_uma(http.clone(), cfg.uma_api.clone(), uma.clone()));
        let gfl2 = Arc::new(RwLock::new(gfl2::Gfl2Index::default()));
        tokio::spawn(refresh_gfl2(http.clone(), cfg.gfl2_api.clone(), gfl2.clone()));
        let e7 = Arc::new(RwLock::new(e7::E7Index::default()));
        tokio::spawn(refresh_e7(http.clone(), e7.clone()));
        let gbf = Arc::new(RwLock::new(gbf::GbfIndex::default()));
        tokio::spawn(refresh_gbf(http.clone(), cfg.gbf_api.clone(), gbf.clone()));
        let morimens = Arc::new(RwLock::new(morimens::Index::default()));
        tokio::spawn(refresh_morimens(http.clone(), morimens.clone()));
        tokio::spawn(refresh_revenue(http.clone()));
        // Hand every index and per-game API base URL to the command handler. The handler
        // holds these for its whole lifetime, so it can answer /commands without refetching.
        // Per-user userspace (`/space`, `/box`, `/comp`), saved as userspace.json next to state.json.
        // Birthdays read the character lists above, and servers opt in with /config.
        let sources = birthdays::Sources { students: students.clone(), uma: uma.clone(), detectives: detectives.clone() };
        tokio::spawn(birthdays::run(sources, dest.clone(), cfg.state_path.with_file_name("birthdays.json")));
        tokio::spawn(watch::run_resets(watches.clone(), serenity::http::Http::new(&cfg.token), cfg.reset_games.clone(), cfg.state_path.with_file_name("watches.json")));
        let spaces = Arc::new(RwLock::new(userspace::Store::load(cfg.state_path.with_file_name("userspace.json")).await));
        let handler = commands::Handler {
            http: http.clone(),
            silver_palace_bundle_id: cfg.silver_palace_bundle_id.clone(),
            silver_palace_country: cfg.silver_palace_country.clone(),
            guilds,
            spaces: spaces.clone(),
            codes,
            servants,
            nikkes,
            nikke_api: cfg.nikke_api.clone(),
            students,
            zzz,
            zzz_api: cfg.zzz_api.clone(),
            bd2,
            genshin,
            genshin_api: cfg.genshin_api.clone(),
            hi3,
            hi3_api: cfg.hi3_api.clone(),
            hsr,
            hsr_api: cfg.hsr_api.clone(),
            wuwa,
            wuwa_api: cfg.wuwa_api.clone(),
            arknights,
            endfield,
            azurlane,
            nte,
            nte_api: cfg.nte_api.clone(),
            detectives,
            limbus,
            morimens,
            limbus_api: cfg.limbus_api.clone(),
            r1999,
            ptn,
            r1999_api: cfg.r1999_api.clone(),
            pgr,
            pgr_api: cfg.pgr_api.clone(),
            uma,
            gfl2,
            gfl2_api: cfg.gfl2_api.clone(),
            e7,
            e7_api: cfg.e7_api.clone(),
            gbf,
            gbf_api: cfg.gbf_api.clone(),
            events_path: cfg.state_path.with_file_name("events.json"),
            watches,
            reset_games: cfg.reset_games.clone(),
            watches_path: cfg.state_path.with_file_name("watches.json"),
        };
        // GUILDS only: slash commands and autocomplete need no intent, and guild join/leave events
        // (to clean up a server's settings) need GUILDS. It is not a privileged intent.
        let mut client = serenity::Client::builder(&cfg.token, serenity::all::GatewayIntents::GUILDS)
            .event_handler(handler)
            .await?;
        // Run until the gateway dies or we get a shutdown signal, whichever comes first.
        tokio::select! {
            r = client.start() => { error!("gateway stopped: {r:?}"); }
            _ = shutdown() => { info!("shutting down"); }
        }
    } else {
        // No bot: just sit here until told to stop, so the poller and reset jobs keep running.
        shutdown().await;
        info!("shutting down");
    }
    // Stop the background tasks. They run forever, so abort is how we end them.
    poller.abort();
    resets.abort();
    Ok(())
}

// ---------------------------------------------------------------------------
// refresh_* tasks
//
// Every game has one of these. The pattern is the same each time:
//   * download that game's index (or list) via its fetch_* function,
//   * store it in the shared RwLock so the command handler can read it,
//   * sleep before the next refresh: 6h / 12h on success, 10 min on failure.
// The short retry on failure means a flaky API recovers quickly without hammering it.
// The info! message after a success is only a log line; the data itself lives in `out`.
// ---------------------------------------------------------------------------

/// Atlas servant list for /servant. Refreshed daily.
async fn refresh_servants(http: reqwest::Client, out: Arc<RwLock<Vec<atlas::ServantEntry>>>) {
    loop {
        let result = atlas::fetch_list(&http).await;
        health::record("Servant list (Atlas)", &result);
        let wait = match result {
            Ok(l) => {
                info!("loaded {} servants", l.len());
                *out.write().unwrap() = l;
                Duration::from_secs(24 * 3600)
            }
            Err(e) => {
                warn!("servant list load failed: {e:#}");
                Duration::from_secs(600)
            }
        };
        tokio::time::sleep(wait).await;
    }
}

/// Gacha revenue table for `/revenue`. Fetched every 6h; the command reads the cached copy.
async fn refresh_revenue(http: reqwest::Client) {
    loop {
        let wait = match revenue::refresh(&http).await {
            Ok(()) => Duration::from_secs(6 * 3600),
            Err(e) => {
                warn!("revenue table load failed: {e:#}");
                Duration::from_secs(600)
            }
        };
        tokio::time::sleep(wait).await;
    }
}

/// NIKKE roster. Refreshed every 6h because new characters ship often.
async fn refresh_nikkes(http: reqwest::Client, base: String, out: Arc<RwLock<Vec<nikke::NikkeEntry>>>) {
    loop {
        let wait = match nikke::fetch_list(&http, &base).await {
            Ok(l) => {
                info!("loaded {} nikkes", l.len());
                *out.write().unwrap() = l;
                Duration::from_secs(6 * 3600) // new Nikkes land often; refresh more than daily
            }
            Err(e) => {
                warn!("nikke list load failed: {e:#}");
                Duration::from_secs(600)
            }
        };
        tokio::time::sleep(wait).await;
    }
}

/// Blue Archive students (from SchaleDB). Refreshed every 6h.
async fn refresh_students(http: reqwest::Client, base: String, out: Arc<RwLock<Vec<bluearchive::StudentEntry>>>) {
    loop {
        let wait = match bluearchive::fetch_list(&http, &base).await {
            Ok(l) => {
                info!("loaded {} blue archive students", l.len());
                *out.write().unwrap() = l;
                Duration::from_secs(6 * 3600)
            }
            Err(e) => {
                warn!("blue archive student list load failed: {e:#}");
                Duration::from_secs(600)
            }
        };
        tokio::time::sleep(wait).await;
    }
}

async fn refresh_agents(http: reqwest::Client, base: String, out: Arc<RwLock<zzz::ZzzIndex>>) {
    loop {
        let wait = match zzz::fetch_index(&http, &base).await {
            Ok(idx) => {
                info!("loaded {} zzz agents and {} w-engines (v{})", idx.agents.len(), idx.wengines.len(), idx.version);
                *out.write().unwrap() = idx;
                Duration::from_secs(6 * 3600)
            }
            Err(e) => {
                warn!("zzz agent list load failed: {e:#}");
                Duration::from_secs(600)
            }
        };
        tokio::time::sleep(wait).await;
    }
}

async fn refresh_bd2(http: reqwest::Client, base: String, out: Arc<RwLock<Vec<bd2::Bd2Entry>>>) {
    loop {
        let wait = match bd2::fetch_list(&http, &base).await {
            Ok(l) => {
                info!("loaded {} brown dust 2 characters", l.len());
                *out.write().unwrap() = l;
                Duration::from_secs(6 * 3600)
            }
            Err(e) => {
                warn!("brown dust 2 list load failed: {e:#}");
                Duration::from_secs(600)
            }
        };
        tokio::time::sleep(wait).await;
    }
}

async fn refresh_genshin(http: reqwest::Client, base: String, out: Arc<RwLock<genshin::GenshinIndex>>) {
    loop {
        let wait = match genshin::fetch_index(&http, &base).await {
            Ok(idx) => {
                info!("loaded {} genshin characters and {} weapons (v{})", idx.chars.len(), idx.weapons.len(), idx.version);
                *out.write().unwrap() = idx;
                Duration::from_secs(6 * 3600)
            }
            Err(e) => {
                warn!("genshin list load failed: {e:#}");
                Duration::from_secs(600)
            }
        };
        tokio::time::sleep(wait).await;
    }
}

async fn refresh_hi3(http: reqwest::Client, api: String, out: Arc<RwLock<hi3::Hi3Index>>) {
    loop {
        let wait = match hi3::fetch_index(&http, &api).await {
            Ok(index) => {
                info!("loaded {} HI3 battlesuits and {} weapons", index.battlesuits.len(), index.weapons.len());
                *out.write().unwrap() = index;
                Duration::from_secs(6 * 3600)
            }
            Err(e) => {
                warn!("Honkai Impact 3rd index load failed: {e:#}");
                Duration::from_secs(600)
            }
        };
        tokio::time::sleep(wait).await;
    }
}

async fn refresh_hsr(http: reqwest::Client, base: String, out: Arc<RwLock<hsr::HsrIndex>>) {
    loop {
        let wait = match hsr::fetch_index(&http, &base).await {
            Ok(idx) => {
                info!("loaded {} hsr characters and {} light cones (v{})", idx.chars.len(), idx.lightcones.len(), idx.version);
                *out.write().unwrap() = idx;
                Duration::from_secs(6 * 3600)
            }
            Err(e) => {
                warn!("hsr list load failed: {e:#}");
                Duration::from_secs(600)
            }
        };
        tokio::time::sleep(wait).await;
    }
}

async fn refresh_wuwa(http: reqwest::Client, base: String, out: Arc<RwLock<wuwa::WuwaIndex>>) {
    loop {
        let wait = match wuwa::fetch_index(&http, &base).await {
            Ok(idx) => {
                info!("loaded {} wuwa resonators and {} weapons (v{})", idx.chars.len(), idx.weapons.len(), idx.version);
                *out.write().unwrap() = idx;
                Duration::from_secs(6 * 3600)
            }
            Err(e) => {
                warn!("wuwa list load failed: {e:#}");
                Duration::from_secs(600)
            }
        };
        tokio::time::sleep(wait).await;
    }
}

async fn refresh_arknights(
    http: reqwest::Client,
    data_base: String,
    img_base: String,
    out: Arc<RwLock<Vec<arknights::ArknightsEntry>>>,
) {
    loop {
        let wait = match arknights::fetch_list(&http, &data_base, &img_base).await {
            Ok(l) => {
                info!("loaded {} arknights operators", l.len());
                *out.write().unwrap() = l;
                Duration::from_secs(12 * 3600)
            }
            Err(e) => {
                warn!("arknights list load failed: {e:#}");
                Duration::from_secs(600)
            }
        };
        tokio::time::sleep(wait).await;
    }
}

async fn refresh_endfield(http: reqwest::Client, base: String, out: Arc<RwLock<endfield::EndfieldIndex>>) {
    loop {
        let wait = match endfield::fetch_index(&http, &base).await {
            Ok(idx) => {
                info!("loaded {} endfield operators and {} weapons", idx.chars.len(), idx.weapons.len());
                *out.write().unwrap() = idx;
                Duration::from_secs(6 * 3600)
            }
            Err(e) => {
                warn!("endfield list load failed: {e:#}");
                Duration::from_secs(600)
            }
        };
        tokio::time::sleep(wait).await;
    }
}

async fn refresh_azurlane(http: reqwest::Client, base: String, out: Arc<RwLock<azurlane::AzurLaneIndex>>) {
    loop {
        let wait = match azurlane::fetch_index(&http, &base).await {
            Ok(idx) => {
                info!("loaded {} azur lane ships and {} equipments", idx.ships.len(), idx.equips.len());
                *out.write().unwrap() = idx;
                Duration::from_secs(12 * 3600)
            }
            Err(e) => {
                warn!("azur lane list load failed: {e:#}");
                Duration::from_secs(600)
            }
        };
        tokio::time::sleep(wait).await;
    }
}

async fn refresh_detectives(http: reqwest::Client, base: String, out: Arc<RwLock<detective::DetectiveIndex>>) {
    loop {
        let wait = match detective::fetch_index(&http, &base).await {
            Ok(idx) => {
                info!("loaded {} silver palace characters", idx.detectives.len());
                *out.write().unwrap() = idx;
                Duration::from_secs(24 * 3600)
            }
            Err(e) => {
                warn!("silver palace character load failed: {e:#}");
                Duration::from_secs(600)
            }
        };
        tokio::time::sleep(wait).await;
    }
}

async fn refresh_nte(http: reqwest::Client, base: String, out: Arc<RwLock<nte::NteIndex>>) {
    loop {
        let wait = match nte::fetch_index(&http, &base).await {
            Ok(idx) => {
                info!("loaded {} nte characters and {} arcs (v{})", idx.chars.len(), idx.weapons.len(), idx.version);
                *out.write().unwrap() = idx;
                Duration::from_secs(6 * 3600)
            }
            Err(e) => {
                warn!("nte list load failed: {e:#}");
                Duration::from_secs(600)
            }
        };
        tokio::time::sleep(wait).await;
    }
}

async fn refresh_limbus(http: reqwest::Client, api: String, out: Arc<RwLock<limbus::LimbusIndex>>) {
    loop {
        let wait = match limbus::fetch_index(&http, &api).await {
            Ok(idx) => {
                info!("loaded {} limbus identities and {} e.g.o", idx.identities.len(), idx.egos.len());
                *out.write().unwrap() = idx;
                Duration::from_secs(12 * 3600)
            }
            Err(e) => {
                warn!("limbus list load failed: {e:#}");
                Duration::from_secs(600)
            }
        };
        tokio::time::sleep(wait).await;
    }
}

async fn refresh_r1999(http: reqwest::Client, api: String, out: Arc<RwLock<r1999::R1999Index>>) {
    loop {
        let wait = match r1999::fetch_index(&http, &api).await {
            Ok(idx) => {
                info!("loaded {} reverse: 1999 arcanists and {} psychubes", idx.arcanists.len(), idx.psychubes.len());
                *out.write().unwrap() = idx;
                Duration::from_secs(12 * 3600)
            }
            Err(e) => {
                warn!("r1999 list load failed: {e:#}");
                Duration::from_secs(600)
            }
        };
        tokio::time::sleep(wait).await;
    }
}

async fn refresh_pgr(http: reqwest::Client, api: String, out: Arc<RwLock<pgr::PgrIndex>>) {
    loop {
        let wait = match pgr::fetch_index(&http, &api).await {
            Ok(idx) => {
                info!("loaded {} pgr constructs and {} 6★ weapons", idx.constructs.len(), idx.weapons.len());
                *out.write().unwrap() = idx;
                Duration::from_secs(12 * 3600)
            }
            Err(e) => {
                warn!("pgr list load failed: {e:#}");
                Duration::from_secs(600)
            }
        };
        tokio::time::sleep(wait).await;
    }
}

async fn refresh_uma(http: reqwest::Client, base: String, out: Arc<RwLock<umamusume::UmaIndex>>) {
    loop {
        let wait = match umamusume::fetch_index(&http, &base).await {
            Ok(idx) => {
                info!("loaded {} umamusume characters and {} support cards", idx.chars.len(), idx.supports.len());
                *out.write().unwrap() = idx;
                Duration::from_secs(12 * 3600)
            }
            Err(e) => {
                warn!("umamusume list load failed: {e:#}");
                Duration::from_secs(600)
            }
        };
        tokio::time::sleep(wait).await;
    }
}

async fn refresh_gfl2(http: reqwest::Client, base: String, out: Arc<RwLock<gfl2::Gfl2Index>>) {
    loop {
        let wait = match gfl2::fetch_index(&http, &base).await {
            Ok(idx) => {
                info!("loaded {} gfl2 dolls and {} weapons", idx.dolls.len(), idx.weapons.len());
                *out.write().unwrap() = idx;
                Duration::from_secs(12 * 3600)
            }
            Err(e) => {
                warn!("gfl2 list load failed: {e:#}");
                Duration::from_secs(600)
            }
        };
        tokio::time::sleep(wait).await;
    }
}

async fn refresh_e7(http: reqwest::Client, out: Arc<RwLock<e7::E7Index>>) {
    loop {
        let wait = match e7::fetch_index(&http).await {
            Ok(idx) => {
                info!("loaded {} epic seven heroes and {} artifacts", idx.heroes.len(), idx.artifacts.len());
                *out.write().unwrap() = idx;
                Duration::from_secs(12 * 3600)
            }
            Err(e) => {
                warn!("epic seven list load failed: {e:#}");
                Duration::from_secs(600)
            }
        };
        tokio::time::sleep(wait).await;
    }
}

async fn refresh_gbf(http: reqwest::Client, base: String, out: Arc<RwLock<gbf::GbfIndex>>) {
    loop {
        let wait = match gbf::fetch_seed_index(&http, &base).await {
            Ok(idx) => {
                info!("loaded {} gbf seed chars and {} seed weapons", idx.chars.len(), idx.weapons.len());
                *out.write().unwrap() = idx;
                Duration::from_secs(12 * 3600)
            }
            Err(e) => {
                warn!("gbf seed load failed: {e:#}");
                Duration::from_secs(600)
            }
        };
        tokio::time::sleep(wait).await;
    }
}

/// Runs the update poller. If it fails at startup it logs and exits,
/// but the bot and the reset reminders keep running.
async fn poll_loop(cfg: Arc<Config>, http: reqwest::Client, dest: Arc<notify::Dest>, watches: Arc<tokio::sync::Mutex<watch::Store>>) {
    if let Err(e) = poll_inner(&cfg, &http, &dest, watches).await {
        error!("poller stopped: {e:#}");
    }
}

/// The update-check loop. Every `interval` it checks each enabled source, compares the
/// version against `state.json`, and posts an embed when a version has changed.
async fn poll_inner(cfg: &Config, http: &reqwest::Client, dest: &notify::Dest, watches: Arc<tokio::sync::Mutex<watch::Store>>) -> Result<()> {
    // Last-seen versions. A missing file is fine: the first run just records baselines.
    let mut state = State::load(&cfg.state_path).await;
    // The event cache sits next to state.json. The FGO-only file from before is read once, on upgrade.
    let events_path = cfg.state_path.with_file_name("events.json");
    let mut events = events::EventCache::load(&events_path, &cfg.state_path.with_file_name("fgo_events.json")).await;
    // Seen HoYoLAB notice links, for maintenance and banner alerts (`notices.rs`).
    let notices_path = cfg.state_path.with_file_name("notices.json");
    let mut notices = notices::NoticeCache::load(&notices_path).await;

    info!("started; checking every {:?}", cfg.interval);
    let mut ticker = tokio::time::interval(cfg.interval);
    loop {
        // The first tick fires immediately, so we check once at startup.
        ticker.tick().await;

        // Collect what we can see this tick. A failing source is logged and skipped;
        // it never stops the other sources from being checked.
        let mut seen: Vec<Observation> = Vec::new();
        if cfg.fgo_check {
            let result = sources::fgo_jp_store(http, &cfg.fgo_bundle_id, &cfg.fgo_country).await;
            health::record("FGO JP App Store", &result);
            match result {
                Ok(o) => seen.push(o),
                Err(e) => warn!("fgo store check failed: {e:#}"),
            }
        }
        if cfg.atlas_check {
            let result = sources::atlas_jp(http).await;
            health::record("Atlas JP data", &result);
            match result {
                Ok(o) => seen.push(o),
                Err(e) => warn!("atlas check failed: {e:#}"),
            }
        }

        // NIKKE is checked through the App Store, so it needs the bundle id and store country.
        if cfg.nikke_check {
            let result = sources::nikke_store(http, &cfg.nikke_bundle_id, &cfg.nikke_country).await;
            health::record("NIKKE App Store", &result);
            match result {
                Ok(o) => seen.push(o),
                Err(e) => warn!("nikke check failed: {e:#}"),
            }
        }

        if cfg.morimens_check {
            let result = sources::morimens_store(http, &cfg.morimens_bundle_id, &cfg.morimens_country).await;
            health::record("Morimens App Store", &result);
            match result {
                Ok(o) => seen.push(o),
                Err(e) => warn!("morimens check failed: {e:#}"),
            }
        }

        if cfg.silver_palace_check {
            let result = sources::silver_palace_store(http, &cfg.silver_palace_bundle_id, &cfg.silver_palace_country).await;
            health::record("Silver Palace App Store", &result);
            match result {
                Ok(o) => seen.push(o),
                Err(e) => warn!("silver palace check failed: {e:#}"),
            }
        }

        for w in cfg.store_watches.iter().filter(|w| w.check) {
            let result = sources::app_store(http, w.game, w.source, &w.bundle_id, &w.country).await;
            health::record(&format!("{} App Store", w.game), &result);
            match result {
                Ok(o) => seen.push(o),
                Err(e) => warn!("{} check failed: {e:#}", w.game),
            }
        }

        // A new Atlas JP version means the game was patched, so event data may have changed.
        let atlas_moved = seen.iter().any(|o| {
            o.source == sources::ATLAS_JP_SOURCE && state.0.get(o.source).map(String::as_str) != Some(o.version.as_str())
        });
        if cfg.event_alerts {
            events::tick(http, dest, &cfg, &mut events, &events_path, atlas_moved).await;
            watches.lock().await.tick(&serenity::http::Http::new(&cfg.token), &events, events::now(), &cfg.state_path.with_file_name("watches.json")).await;
        }
        if cfg.notice_alerts {
            notices::tick(http, dest, &mut notices, &notices_path).await;
        }

        // Compare each observation with the saved version and announce real changes.
        for obs in seen {
            let old = state.0.get(obs.source).cloned();
            // Same version as last time: nothing to do.
            if old.as_deref() == Some(obs.version.as_str()) {
                continue;
            }
            // First run for a source only records the baseline (no spam).
            if let Some(old) = old {
                info!("{}: {old} -> {}", obs.source, obs.version);
                if let Err(e) = send_update(dest, &obs, &old).await {
                    // Discord was unreachable. Skip saving so the next tick sees the
                    // change again and retries the notification.
                    error!("discord send failed, will retry next tick: {e:#}");
                    continue; // don't record, so we retry
                }
            } else {
                info!("{}: baseline {}", obs.source, obs.version);
            }
            // Record the new version and write state.json straight away, so a restart
            // doesn't announce the same update twice.
            state.0.insert(obs.source.to_string(), obs.version);
            if let Err(e) = state.save(&cfg.state_path).await {
                error!("could not save state: {e:#}");
            }
        }
    }
}

/// Builds the "update detected" embed and sends it. `old` is the previously saved version.
async fn send_update(dest: &notify::Dest, o: &Observation, old: &str) -> Result<()> {
    let mut desc = format!("**{}**\n`{old}` → `{}`", o.source, o.version);
    // Add release notes if the source provided any. Discord caps embed text, so trim to
    // 900 characters (counted as chars, not bytes, so Japanese text isn't cut mid-character).
    if let Some(n) = o.notes.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
        let short: String = n.chars().take(900).collect();
        desc.push_str(&format!("\n\n{short}{}", if n.chars().count() > 900 { "…" } else { "" }));
    }
    let mut embed = CreateEmbed::new()
        .title(format!("{} update detected!", o.game))
        .description(desc)
        .colour(0xE5B93C)
        .footer(CreateEmbedFooter::new(o.source));
    if let Some(l) = &o.link {
        embed = embed.url(l);
    }
    dest.send(o.game, embed).await
}

/// Resolves when the process is asked to stop: Ctrl+C everywhere, plus SIGTERM on Unix
/// (which is what systemd and Docker send on stop).
async fn shutdown() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut term = signal(SignalKind::terminate()).expect("sigterm");
        tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = term.recv() => {} }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}

// Keep the last good roster during transient wiki failures.
// (A failed fetch leaves `out` alone, so the old roster stays in use until a fetch succeeds.)
/// Morimens Awakeners and Wheels of Destiny, from its Fandom wiki. Refreshed every 12h.
async fn refresh_morimens(http: reqwest::Client, out: Arc<RwLock<morimens::Index>>) {
    loop {
        let result = morimens::fetch_index(&http).await;
        health::record("Morimens index", &result);
        let wait = match result {
            Ok(idx) => {
                info!("loaded {} morimens awakeners and {} wheels", idx.chars.len(), idx.wheels.len());
                *out.write().unwrap() = idx;
                Duration::from_secs(12 * 3600)
            }
            Err(e) => {
                warn!("morimens index load failed: {e:#}");
                Duration::from_secs(600)
            }
        };
        tokio::time::sleep(wait).await;
    }
}

async fn refresh_ptn(http: reqwest::Client, out: Arc<RwLock<Vec<ptn::Sinner>>>) {
    loop {
        let wait = match ptn::fetch_index(&http).await {
            Ok(list) => { info!("loaded {} PTN Sinners", list.len()); *out.write().unwrap() = list; Duration::from_secs(12 * 3600) }
            Err(e) => { warn!("PTN roster load failed: {e:#}"); Duration::from_secs(600) }
        };
        tokio::time::sleep(wait).await;
    }
}
