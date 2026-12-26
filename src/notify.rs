//! Delivery to the configured channel, DM recipients, and each server's own alert channel.
use crate::{config::Config, guilds::Store};
use anyhow::Result;
use serenity::{
    builder::{CreateEmbed, CreateMessage},
    http::{Http, HttpError},
    model::id::{ChannelId, UserId},
};
use std::{
    sync::{Arc, RwLock},
    time::Duration,
};
use tracing::{info, warn};

/// Adds the request and HTTP status to a failed Discord call. Serenity's own message leaves them out,
/// and when Discord's error body isn't JSON that message only says it couldn't be decoded.
fn with_status(e: serenity::Error) -> anyhow::Error {
    let context = match &e {
        serenity::Error::Http(HttpError::UnsuccessfulRequest(r)) => Some(format!("{} {} returned HTTP {}", r.method, r.url, r.status_code)),
        _ => None,
    };
    let err = anyhow::Error::from(e);
    match context {
        Some(c) => err.context(c),
        None => err,
    }
}

/// Waits between background retries of a destination that failed for a passing reason.
const RETRY_DELAYS: [Duration; 3] = [Duration::from_secs(30), Duration::from_secs(120), Duration::from_secs(600)];

/// One place an alert goes, with the role to mention there.
#[derive(Clone, Copy)]
enum Target {
    Channel(ChannelId, Option<u64>),
    Dm(UserId),
}

impl std::fmt::Display for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Target::Channel(id, _) => write!(f, "channel {id}"),
            Target::Dm(user) => write!(f, "DM to user {user}"),
        }
    }
}

async fn deliver(http: &Http, target: Target, embed: CreateEmbed) -> serenity::Result<()> {
    let mut msg = CreateMessage::new().embed(embed);
    match target {
        Target::Channel(id, role) => {
            if let Some(r) = role {
                msg = msg.content(format!("<@&{r}>"));
            }
            id.send_message(http, msg).await?;
        }
        Target::Dm(user) => {
            user.create_dm_channel(http).await?.send_message(http, msg).await?;
        }
    }
    Ok(())
}

/// True if trying again could work: network trouble, a Discord server error or a rate limit.
/// Other refusals (no permission, deleted channel, closed DMs) stay until someone changes something.
fn is_transient(e: &serenity::Error) -> bool {
    match e {
        serenity::Error::Http(HttpError::UnsuccessfulRequest(r)) => r.status_code.is_server_error() || r.status_code.as_u16() == 429,
        serenity::Error::Model(_) => false,
        _ => true,
    }
}

/// Retries one destination in the background. Pending retries are lost if the bot stops.
fn retry_later(http: Arc<Http>, target: Target, embed: CreateEmbed, delays: &'static [Duration]) {
    tokio::spawn(async move {
        for (i, delay) in delays.iter().enumerate() {
            tokio::time::sleep(*delay).await;
            match deliver(&http, target, embed.clone()).await {
                Ok(()) => return info!("alert delivered to {target} on retry {}", i + 1),
                Err(e) => {
                    let transient = is_transient(&e);
                    warn!("retry {} of alert to {target} failed: {:#}", i + 1, with_status(e));
                    if !transient {
                        return;
                    }
                }
            }
        }
        warn!("giving up on alert to {target}");
    });
}

pub struct Dest {
    http: Arc<Http>,
    channel: Option<ChannelId>,
    dms: Vec<UserId>,
    role: Option<u64>,
    guilds: Arc<RwLock<Store>>,
    retry_delays: &'static [Duration],
}

impl Dest {
    pub fn new(cfg: &Config, guilds: Arc<RwLock<Store>>) -> Self {
        Self {
            http: Arc::new(Http::new(&cfg.token)),
            channel: cfg.channel_id.map(ChannelId::new),
            dms: cfg.dm_user_ids.iter().map(|&i| UserId::new(i)).collect(),
            role: cfg.ping_role_id,
            guilds,
            retry_delays: &RETRY_DELAYS,
        }
    }

    /// Sends an alert for `game` (its label, e.g. "FGO JP") to the env channel and DMs, and to every
    /// server that follows that game.
    ///
    /// Err means nothing was delivered and the caller should send the whole alert again later.
    /// Ok means the caller is done: any destination that failed for a passing reason is retried
    /// here, on its own, so the ones that already have the alert don't get it twice.
    pub async fn send(&self, game: &str, embed: CreateEmbed) -> Result<()> {
        self.dispatch(game, embed, true).await
    }

    /// Like `send`, for callers that won't send again: retries here even if nothing was delivered.
    pub async fn send_once(&self, game: &str, embed: CreateEmbed) -> Result<()> {
        self.dispatch(game, embed, false).await
    }

    async fn dispatch(&self, game: &str, embed: CreateEmbed, caller_retries: bool) -> Result<()> {
        // (target, whether it is the operator's own, from the env settings)
        let mut targets: Vec<(Target, bool)> = Vec::new();
        if let Some(ch) = self.channel {
            targets.push((Target::Channel(ch, self.role), true));
        }
        targets.extend(self.dms.iter().map(|&u| (Target::Dm(u), true)));
        // Copy the targets out so the lock isn't held across the awaits below.
        let server_channels = self.guilds.read().unwrap().destinations_for(game);
        for (id, role) in server_channels {
            if self.channel.map(|c| c.get()) != Some(id) {
                targets.push((Target::Channel(ChannelId::new(id), role), false));
            }
        }

        let mut delivered = false;
        let mut retry = Vec::new();
        // The failure that makes the caller send again, if nothing gets through.
        let mut last_err = None;
        for (target, is_env) in targets {
            match deliver(&self.http, target, embed.clone()).await {
                Ok(()) => delivered = true,
                Err(e) => {
                    let transient = is_transient(&e);
                    let e = with_status(e);
                    warn!("could not send {game} alert to {target}: {e:#}");
                    if transient {
                        retry.push(target);
                    }
                    // A server's broken channel must not hold the alert back for good.
                    if is_env || transient {
                        last_err = Some(e);
                    }
                }
            }
        }
        if delivered || !caller_retries {
            for target in retry {
                retry_later(self.http.clone(), target, embed.clone(), self.retry_delays);
            }
        }
        match (delivered, last_err) {
            (false, Some(e)) => Err(e),
            _ => Ok(()),
        }
    }

    /// Posts a birthday embed to the servers that asked for birthdays. No ping, and nothing goes to
    /// the env channel or DMs.
    pub async fn send_birthdays(&self, game: &str, embed: CreateEmbed) {
        let channels = self.guilds.read().unwrap().birthday_channels(game);
        for id in channels {
            let target = Target::Channel(ChannelId::new(id), None);
            if let Err(e) = deliver(&self.http, target, embed.clone()).await {
                let transient = is_transient(&e);
                warn!("could not post {game} birthdays to {target}: {:#}", with_status(e));
                if transient {
                    retry_later(self.http.clone(), target, embed.clone(), self.retry_delays);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serenity::http::HttpBuilder;
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
        sync::Mutex,
    };

    const FAST: [Duration; 3] = [Duration::from_millis(20); 3];

    /// A stand-in for Discord on localhost. `status` picks the answer from the channel id and how
    /// many times that channel was tried before. Returns the URL and the channels posted to.
    fn fake_discord(status: fn(u64, usize) -> u16) -> (String, Arc<Mutex<Vec<u64>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let hits = Arc::new(Mutex::new(Vec::new()));
        let seen = hits.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut reader = BufReader::new(stream.unwrap());
                let (mut channel, mut len) = (0, 0);
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some(rest) = line.split("/channels/").nth(1) {
                        channel = rest.split('/').next().unwrap().parse().unwrap();
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap();
                    }
                }
                reader.read_exact(&mut vec![0; len]).unwrap();
                let code = {
                    let mut seen = seen.lock().unwrap();
                    let before = seen.iter().filter(|&&c| c == channel).count();
                    seen.push(channel);
                    status(channel, before)
                };
                // A minimal message object, which serenity needs to count the send as done.
                let body = if code == 200 {
                    r#"{"id":"1","channel_id":"1","author":{"id":"1","username":"a","discriminator":"0000","avatar":null},"content":"","timestamp":"2026-01-01T00:00:00Z","edited_timestamp":null,"tts":false,"mention_everyone":false,"mentions":[],"mention_roles":[],"attachments":[],"embeds":[],"pinned":false,"type":0}"#
                } else {
                    r#"{"code":0,"message":"no"}"#
                };
                let reply = format!("HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
                reader.get_mut().write_all(reply.as_bytes()).unwrap();
            }
        });
        (url, hits)
    }

    /// A Dest with no env destinations, and one server following FGO per channel.
    async fn dest(url: String, channels: &[u64]) -> Dest {
        let mut store = Store::load("does-not-exist/guilds.json".into()).await;
        for (guild, &channel) in channels.iter().enumerate() {
            store.update(guild as u64 + 1, |s| {
                s.channel = Some(channel);
                s.track("fgo", None);
            });
        }
        let http = HttpBuilder::new("token").proxy(url).ratelimiter_disabled(true).build();
        Dest { http: Arc::new(http), channel: None, dms: Vec::new(), role: None, guilds: Arc::new(RwLock::new(store)), retry_delays: &FAST }
    }

    async fn count(hits: &Mutex<Vec<u64>>, channel: u64) -> usize {
        tokio::time::sleep(Duration::from_millis(500)).await;
        hits.lock().unwrap().iter().filter(|&&c| c == channel).count()
    }

    #[tokio::test]
    async fn retries_only_the_channel_that_failed() {
        let (url, hits) = fake_discord(|ch, before| if ch == 200 && before < 2 { 500 } else { 200 });
        let dest = dest(url, &[100, 200]).await;
        assert!(dest.send("FGO JP", CreateEmbed::new()).await.is_ok());
        assert_eq!(count(&hits, 200).await, 3);
        assert_eq!(count(&hits, 100).await, 1);
    }

    #[tokio::test]
    async fn asks_the_caller_to_retry_when_nothing_got_through() {
        let (url, hits) = fake_discord(|_, _| 502);
        let dest = dest(url, &[100]).await;
        assert!(dest.send("FGO JP", CreateEmbed::new()).await.is_err());
        // The caller owns the retry, so none is made here as well.
        assert_eq!(count(&hits, 100).await, 1);
    }

    #[tokio::test]
    async fn retries_itself_when_the_caller_will_not_then_gives_up() {
        let (url, hits) = fake_discord(|_, _| 502);
        let dest = dest(url, &[100]).await;
        assert!(dest.send_once("FGO JP", CreateEmbed::new()).await.is_err());
        assert_eq!(count(&hits, 100).await, 1 + FAST.len());
    }

    #[tokio::test]
    async fn a_refused_server_channel_is_neither_retried_nor_blocking() {
        let (url, hits) = fake_discord(|_, _| 403);
        let dest = dest(url, &[100]).await;
        assert!(dest.send("FGO JP", CreateEmbed::new()).await.is_ok());
        assert_eq!(count(&hits, 100).await, 1);
    }
}
