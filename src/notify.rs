//! Delivery to the configured channel, DM recipients, and each server's own alert channel.
use crate::{config::Config, guilds::Store};
use anyhow::Result;
use serenity::{
    builder::{CreateEmbed, CreateMessage},
    http::{Http, HttpError},
    model::id::{ChannelId, UserId},
};
use std::sync::{Arc, RwLock};
use tracing::warn;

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

pub struct Dest {
    http: Http,
    channel: Option<ChannelId>,
    dms: Vec<UserId>,
    role: Option<u64>,
    guilds: Arc<RwLock<Store>>,
}

impl Dest {
    pub fn new(cfg: &Config, guilds: Arc<RwLock<Store>>) -> Self {
        Self {
            http: Http::new(&cfg.token),
            channel: cfg.channel_id.map(ChannelId::new),
            dms: cfg.dm_user_ids.iter().map(|&i| UserId::new(i)).collect(),
            role: cfg.ping_role_id,
            guilds,
        }
    }

    /// Sends an alert for `game` (its label, e.g. "FGO JP") to the env channel and DMs, and to every
    /// server that follows that game. Ok if at least one env destination received it; Err (so the
    /// caller retries) only when all env destinations failed. Server channels are best-effort.
    pub async fn send(&self, game: &str, embed: CreateEmbed) -> Result<()> {
        let mut delivered = false;
        let mut last_err = None;
        if let Some(ch) = self.channel {
            let mut msg = CreateMessage::new().embed(embed.clone());
            if let Some(r) = self.role {
                msg = msg.content(format!("<@&{r}>"));
            }
            match ch.send_message(&self.http, msg).await {
                Ok(_) => delivered = true,
                Err(e) => last_err = Some(with_status(e)),
            }
        }
        for &u in &self.dms {
            // DMs fail if the user closed DMs / shares no server with the bot: log, don't abort.
            let res = async {
                let dm = u.create_dm_channel(&self.http).await.map_err(with_status)?;
                dm.send_message(&self.http, CreateMessage::new().embed(embed.clone())).await.map_err(with_status)?;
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
        // Copy the targets out so the lock isn't held across the awaits below.
        let server_channels = self.guilds.read().unwrap().destinations_for(game);
        for (id, role) in server_channels {
            if self.channel.map(|c| c.get()) == Some(id) {
                continue; // already got it as the env channel
            }
            let mut msg = CreateMessage::new().embed(embed.clone());
            if let Some(r) = role {
                msg = msg.content(format!("<@&{r}>"));
            }
            if let Err(e) = ChannelId::new(id).send_message(&self.http, msg).await.map_err(with_status) {
                warn!("could not post {game} alert to channel {id}: {e:#}");
            }
        }
        match (delivered, last_err) {
            (false, Some(e)) => Err(e),
            _ => Ok(()),
        }
    }

    /// Posts a birthday embed to the servers that asked for birthdays. No ping, and nothing goes to
    /// the env channel or DMs. Best-effort, like other server channels.
    pub async fn send_birthdays(&self, game: &str, embed: CreateEmbed) {
        let channels = self.guilds.read().unwrap().birthday_channels(game);
        for id in channels {
            let msg = CreateMessage::new().embed(embed.clone());
            if let Err(e) = ChannelId::new(id).send_message(&self.http, msg).await.map_err(with_status) {
                warn!("could not post {game} birthdays to channel {id}: {e:#}");
            }
        }
    }
}
