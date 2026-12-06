mod arknights;
mod atlas;
mod azurlane;
mod bd2;
mod bluearchive;
mod commands;
mod config;
mod describe;
mod e7;
mod endfield;
mod gbf;
mod genshin;
mod gfl2;
mod hi3;
mod hsr;
mod limbus;
mod nikke;
mod notify;
mod nte;
mod pgr;
mod ptn;
mod r1999;
mod reset;
mod search;
mod sources;
mod state;
mod tierlist;
mod umamusume;
mod wuwa;
mod zzz;

use anyhow::Result;
use config::Config;
use regex::Regex;
use serenity::builder::{CreateEmbed, CreateEmbedFooter};
use sources::Observation;
use state::State;
use std::{sync::{Arc, RwLock}, time::Duration};
use tracing::{error, info, warn};

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let cfg = Arc::new(Config::from_env()?);
    let http = sources::client()?;

    let dest = Arc::new(notify::Dest::new(&cfg));
    let poller = tokio::spawn(poll_loop(cfg.clone(), http.clone(), dest.clone()));
    let resets = tokio::spawn(reset::run(cfg.clone(), dest));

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
        let handler = commands::Handler {
            http: http.clone(),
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
            limbus,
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
        };
        let mut client = serenity::Client::builder(&cfg.token, serenity::all::GatewayIntents::empty())
            .event_handler(handler)
            .await?;
        tokio::select! {
            r = client.start() => { error!("gateway stopped: {r:?}"); }
            _ = shutdown() => { info!("shutting down"); }
        }
    } else {
        shutdown().await;
        info!("shutting down");
    }
    poller.abort();
    resets.abort();
    Ok(())
}

async fn refresh_servants(http: reqwest::Client, out: Arc<RwLock<Vec<atlas::ServantEntry>>>) {
    loop {
        let wait = match atlas::fetch_list(&http).await {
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

async fn poll_loop(cfg: Arc<Config>, http: reqwest::Client, dest: Arc<notify::Dest>) {
    if let Err(e) = poll_inner(&cfg, &http, &dest).await {
        error!("poller stopped: {e:#}");
    }
}

async fn poll_inner(cfg: &Config, http: &reqwest::Client, dest: &notify::Dest) -> Result<()> {
    let re = Regex::new(&cfg.blackmod_regex)?;
    let mut state = State::load(&cfg.state_path).await;

    info!("started; checking every {:?}", cfg.interval);
    let mut ticker = tokio::time::interval(cfg.interval);
    loop {
        ticker.tick().await;

        let mut seen: Vec<Observation> = Vec::new();
        if let Some(url) = &cfg.blackmod_url {
            match sources::blackmod(http, url, &re).await {
                Ok(o) => seen.push(o),
                Err(e) => warn!("blackmod check failed: {e:#}"),
            }
        }
        if cfg.atlas_check {
            match sources::atlas_jp(http).await {
                Ok(o) => seen.push(o),
                Err(e) => warn!("atlas check failed: {e:#}"),
            }
        }

        if cfg.nikke_check {
            match sources::nikke_store(http, &cfg.nikke_bundle_id, &cfg.nikke_country).await {
                Ok(o) => seen.push(o),
                Err(e) => warn!("nikke check failed: {e:#}"),
            }
        }

        for obs in seen {
            let old = state.0.get(obs.source).cloned();
            if old.as_deref() == Some(obs.version.as_str()) {
                continue;
            }
            // First run for a source only records the baseline (no spam).
            if let Some(old) = old {
                info!("{}: {old} -> {}", obs.source, obs.version);
                if let Err(e) = send_update(dest, &obs, &old).await {
                    error!("discord send failed, will retry next tick: {e:#}");
                    continue; // don't record, so we retry
                }
            } else {
                info!("{}: baseline {}", obs.source, obs.version);
            }
            state.0.insert(obs.source.to_string(), obs.version);
            if let Err(e) = state.save(&cfg.state_path).await {
                error!("could not save state: {e:#}");
            }
        }
    }
}

async fn send_update(dest: &notify::Dest, o: &Observation, old: &str) -> Result<()> {
    let mut desc = format!("**{}**\n`{old}` → `{}`", o.source, o.version);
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
    dest.send(embed).await
}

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
async fn refresh_ptn(http: reqwest::Client, out: Arc<RwLock<Vec<ptn::Sinner>>>) {
    loop {
        let wait = match ptn::fetch_index(&http).await {
            Ok(list) => { info!("loaded {} PTN Sinners", list.len()); *out.write().unwrap() = list; Duration::from_secs(12 * 3600) }
            Err(e) => { warn!("PTN roster load failed: {e:#}"); Duration::from_secs(600) }
        };
        tokio::time::sleep(wait).await;
    }
}
