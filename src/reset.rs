//! Daily-reset reminders: pings at reset time (and optionally shortly before it).
use crate::{config::{Config, ResetGame}, notify::Dest};
use serenity::builder::CreateEmbed;
use std::{sync::Arc, time::{Duration, SystemTime, UNIX_EPOCH}};
use tracing::{error, info};

const DAY: u64 = 86_400;

/// Current unix time in seconds. Returns 0 if the clock is somehow before 1970.
fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// First unix time strictly after `after` that falls on `secs_of_day` UTC.
/// Works because unix time counts whole days from midnight UTC: `after - after % DAY`
/// is the start of today, and adding the time-of-day gives today's occurrence.
pub(crate) fn next_after(after: u64, secs_of_day: u64) -> u64 {
    let t = after - after % DAY + secs_of_day;
    // If today's occurrence is not after `after` yet, use tomorrow's.
    if t > after { t } else { t + DAY }
}

/// Which kind of ping this is: the reset itself, or the heads-up before it.
#[derive(Clone, Copy)]
enum Kind { Reset, Warn }

/// Main reminder loop. Each pass finds the soonest event (a reset or a warning) across all
/// configured games, sleeps until it, posts it, then searches again from that moment on.
pub async fn run(cfg: Arc<Config>, dest: Arc<Dest>) {
    if cfg.reset_games.is_empty() {
        return;
    }
    info!("daily reset reminders on for: {}", cfg.reset_games.iter().map(|g| g.name).collect::<Vec<_>>().join(", "));
    // `after` is the moment we search from. It moves forward to each event we fire,
    // so the same event can never be picked twice.
    let mut after = now();
    loop {
        // Earliest upcoming event across all games.
        let mut best: Option<(u64, Kind, &ResetGame)> = None;
        for g in &cfg.reset_games {
            let reset = next_after(after, g.secs);
            let mut cands = vec![(reset, Kind::Reset)];
            if cfg.reset_warn_minutes > 0 {
                let warn_at = reset - cfg.reset_warn_minutes * 60;
                // If the warning time already passed for this reset, it'll fire for the next one.
                cands.push(if warn_at > after { (warn_at, Kind::Warn) } else { (next_after(after, g.secs) + DAY - cfg.reset_warn_minutes * 60, Kind::Warn) });
            }
            // Keep whichever candidate happens first.
            for (t, k) in cands {
                if best.map_or(true, |(bt, _, _)| t < bt) {
                    best = Some((t, k, g));
                }
            }
        }
        // `best` is only None if there are no games, which we already ruled out above.
        let Some((at, kind, game)) = best else { return };
        // Sleep until the event. saturating_sub stops a negative wait if we're already late.
        tokio::time::sleep(Duration::from_secs(at.saturating_sub(now()))).await;
        after = at;

        // The "next reset" shown in the message is always the next reset after this moment.
        let next_reset = next_after(at, game.secs);
        let embed = match kind {
            Kind::Reset => CreateEmbed::new()
                .title(format!("🌅 {} daily reset!", game.name))
                .description(format!("A new day just started. Don't miss today's rewards ♡\n\n{}\n\nNext reset <t:{next_reset}:R> (<t:{next_reset}:t> your time)", game.checklist))
                .colour(0x7BC67B),
            Kind::Warn => CreateEmbed::new()
                .title(format!("⏰ {} resets soon!", game.name))
                .description(format!("Daily reset <t:{at_reset}:R> (<t:{at_reset}:t> your time). Claim your dailies before then!\n\n{}", game.checklist, at_reset = next_after(at, game.secs)))
                .colour(0xE5B93C),
        };
        if let Err(e) = dest.send_once(game.name, embed).await {
            error!("reset reminder for {} failed: {e:#}", game.name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_reset_is_strictly_after_and_on_time() {
        let reset = 19 * 3600; // 19:00 UTC
        let day0 = 20_000 * DAY;
        assert_eq!(next_after(day0, reset), day0 + reset); // midnight -> today's reset
        assert_eq!(next_after(day0 + reset - 1, reset), day0 + reset);
        assert_eq!(next_after(day0 + reset, reset), day0 + reset + DAY); // exactly at reset -> tomorrow (no double fire)
        assert_eq!(next_after(day0 + reset + 5, reset), day0 + reset + DAY);
        assert_eq!(next_after(day0 + DAY - 1, reset), day0 + DAY + reset);
    }
}
