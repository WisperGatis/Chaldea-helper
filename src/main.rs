mod atlas;
mod commands;
mod config;
mod sources;
mod state;
mod translate;

use anyhow::Result;
use config::Config;
use regex::Regex;
use serenity::{
    builder::{CreateEmbed, CreateMessage},
    http::Http,
    model::id::{ChannelId, UserId},
};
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

    let poller = tokio::spawn(poll_loop(cfg.clone(), http.clone()));

    if cfg.enable_commands {
        let servants = Arc::new(RwLock::new(Vec::new()));
        tokio::spawn(refresh_servants(http.clone(), servants.clone()));
        let handler = commands::Handler {
            http: http.clone(),
            servants,
            translator: Arc::new(translate::Translator::new(
                cfg.anthropic_key.clone(),
                cfg.translate_model.clone(),
                cfg.translation_cache.clone(),
            )),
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

async fn poll_loop(cfg: Arc<Config>, http: reqwest::Client) {
    if let Err(e) = poll_inner(&cfg, &http).await {
        error!("poller stopped: {e:#}");
    }
}

async fn poll_inner(cfg: &Config, http: &reqwest::Client) -> Result<()> {
    let re = Regex::new(&cfg.blackmod_regex)?;
    let discord = Arc::new(Http::new(&cfg.token));
    let channel = cfg.channel_id.map(ChannelId::new);
    let dm_users: Vec<UserId> = cfg.dm_user_ids.iter().map(|&i| UserId::new(i)).collect();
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

        for obs in seen {
            let old = state.0.get(obs.source).cloned();
            if old.as_deref() == Some(obs.version.as_str()) {
                continue;
            }
            // First run for a source only records the baseline (no spam).
            if let Some(old) = old {
                info!("{}: {old} -> {}", obs.source, obs.version);
                if let Err(e) = notify(&discord, channel, &dm_users, cfg.ping_role_id, &obs, &old).await {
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

async fn notify(
    http: &Http,
    ch: Option<ChannelId>,
    dms: &[UserId],
    role: Option<u64>,
    o: &Observation,
    old: &str,
) -> Result<()> {
    let mut embed = CreateEmbed::new()
        .title("FGO JP update detected!")
        .description(format!("**{}**\n`{old}` → `{}`", o.source, o.version))
        .colour(0xE5B93C);
    if let Some(l) = &o.link {
        embed = embed.url(l);
    }
    let mut delivered = false;
    let mut last_err = None;
    if let Some(ch) = ch {
        let mut msg = CreateMessage::new().embed(embed.clone());
        if let Some(r) = role {
            msg = msg.content(format!("<@&{r}>"));
        }
        match ch.send_message(http, msg).await {
            Ok(_) => delivered = true,
            Err(e) => last_err = Some(anyhow::Error::from(e)),
        }
    }
    for &u in dms {
        // DMs fail if the user closed DMs / shares no server with the bot: log, don't abort.
        let res = async {
            let dm = u.create_dm_channel(http).await?;
            dm.send_message(http, CreateMessage::new().embed(embed.clone())).await?;
            anyhow::Ok(())
        }
        .await;
        match res {
            Ok(()) => delivered = true,
            Err(e) => {
                warn!("could not DM user {u}: {e:#}");
                last_err = Some(e);
            }
        }
    }
    match (delivered, last_err) {
        (false, Some(e)) => Err(e),
        _ => Ok(()),
    }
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
