//! `/silver-palace`: the game's App Store listing as a command: store rating, review counts,
//! price, seller and the current version. Read-only; it doesn't affect the version alerts.
use anyhow::{anyhow, Context, Result};
use regex::Regex;
use serenity::builder::{CreateEmbed, CreateEmbedFooter};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

const COLOUR: u32 = 0xC9B037;
/// Google Play package for Silver Palace (the listing's `id=` value).
pub const PLAY_PACKAGE: &str = "com.elementagames.silverpalace.google";
/// Play has no public ratings API, so the listing page is read. It is about 1.3 MB, so it's cached.
const PLAY_FRESH_FOR: Duration = Duration::from_secs(3600);

/// Google Play headline numbers from the listing page.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayRating {
    pub stars: f64,
    /// As the page writes it, e.g. "19.8K".
    pub reviews: String,
    pub url: String,
}

static PLAY_CACHE: Mutex<Option<(Instant, PlayRating)>> = Mutex::new(None);

#[derive(Debug, PartialEq)]
pub struct Listing {
    pub name: String,
    pub seller: String,
    pub price: String,
    pub released: String,
    pub version: String,
    pub version_released: String,
    /// Average over all versions, and the number of ratings behind it.
    pub rating_all: Option<(f64, u64)>,
    /// Average for the current version only, and its rating count.
    pub rating_current: Option<(f64, u64)>,
    pub url: Option<String>,
}

/// Parses an iTunes lookup response for the listing. Missing optional fields come through as None.
pub fn parse(v: &serde_json::Value) -> Result<Listing> {
    let r = v["results"].get(0).ok_or_else(|| anyhow!("no app found for this bundle id"))?;
    let text = |k: &str| r[k].as_str().unwrap_or_default().to_string();
    let rating = |avg: &str, count: &str| {
        Some((r[avg].as_f64()?, r[count].as_u64()?))
    };
    Ok(Listing {
        name: text("trackName"),
        seller: text("sellerName"),
        price: r["formattedPrice"].as_str().unwrap_or("—").to_string(),
        released: text("releaseDate"),
        version: text("version"),
        version_released: text("currentVersionReleaseDate"),
        rating_all: rating("averageUserRating", "userRatingCount"),
        rating_current: rating("averageUserRatingForCurrentVersion", "userRatingCountForCurrentVersion"),
        url: r["trackViewUrl"].as_str().map(String::from),
    })
}

/// Fetches the listing from Apple's public lookup API.
pub async fn fetch(http: &reqwest::Client, bundle_id: &str, country: &str) -> Result<Listing> {
    let v: serde_json::Value = http
        .get("https://itunes.apple.com/lookup")
        .query(&[("bundleId", bundle_id), ("country", country)])
        .send()
        .await
        .context("App Store lookup failed")?
        .error_for_status()
        .context("App Store lookup returned an error status")?
        .json()
        .await
        .context("App Store lookup was not JSON")?;
    parse(&v)
}

/// Builds the `/silver-palace` reply. Errors are plain text for the user, logged in full here.
pub async fn embed_for(http: &reqwest::Client, bundle_id: &str, country: &str) -> Result<CreateEmbed, String> {
    let l = fetch(http, bundle_id, country).await.map_err(|e| {
        tracing::warn!("silver-palace listing: {e:#}");
        "The App Store listing didn't answer, try again in a moment (╥﹏╥)".to_string()
    })?;
    // The Play rating is optional: if it fails, the App Store part still shows.
    let play = match play_rating(http, PLAY_PACKAGE).await {
        Ok(p) => Some(p),
        Err(e) => {
            tracing::warn!("silver-palace Play rating: {e:#}");
            None
        }
    };
    Ok(embed(&l, country, play.as_ref()))
}

static PLAY_STARS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"Rated ([0-9.]+) stars out of five stars"#).expect("static regex"));
static PLAY_REVIEWS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"class="g1rdde">([0-9.,]+K?|[0-9.,]+M?) reviews<"#).expect("static regex"));

/// Reads the headline rating and review count from a Play listing page.
pub fn parse_play(html: &str, package: &str) -> Result<PlayRating> {
    let stars: f64 = PLAY_STARS
        .captures(html)
        .and_then(|c| c[1].parse().ok())
        .ok_or_else(|| anyhow!("no star rating on the Play page"))?;
    let reviews = PLAY_REVIEWS.captures(html).map(|c| c[1].to_string()).unwrap_or_else(|| "?".into());
    Ok(PlayRating { stars, reviews, url: format!("https://play.google.com/store/apps/details?id={package}") })
}

/// The Play rating, from the cache if it is fresh, otherwise from the listing page.
pub async fn play_rating(http: &reqwest::Client, package: &str) -> Result<PlayRating> {
    if let Some((at, r)) = PLAY_CACHE.lock().unwrap_or_else(|p| p.into_inner()).clone() {
        if at.elapsed() < PLAY_FRESH_FOR {
            return Ok(r);
        }
    }
    let html = http
        .get(format!("https://play.google.com/store/apps/details?id={package}&hl=en&gl=us"))
        .send()
        .await
        .context("Play listing request failed")?
        .error_for_status()
        .context("Play listing returned an error status")?
        .text()
        .await
        .context("Play listing body unreadable")?;
    let r = parse_play(&html, package)?;
    *PLAY_CACHE.lock().unwrap_or_else(|p| p.into_inner()) = Some((Instant::now(), r.clone()));
    Ok(r)
}

fn fmt_rating((avg, count): (f64, u64)) -> String {
    format!("{avg:.2} ★ ({count} ratings)")
}

fn embed(l: &Listing, country: &str, play: Option<&PlayRating>) -> CreateEmbed {
    let or_dash = |s: &str| if s.is_empty() { "—".to_string() } else { s.to_string() };
    let mut e = CreateEmbed::new()
        .title(format!("{} — App Store ({})", l.name, country.to_uppercase()))
        .colour(COLOUR)
        .field("Store rating", l.rating_all.map(fmt_rating).unwrap_or_else(|| "—".into()), true)
        .field("Current version rating", l.rating_current.map(fmt_rating).unwrap_or_else(|| "—".into()), true)
        .field("Price", or_dash(&l.price), true)
        .field("Seller", or_dash(&l.seller), true)
        .field("Current version", format!("{} (since {})", or_dash(&l.version), or_dash(&l.version_released.get(..10).unwrap_or_default())), true)
        .field("Released", or_dash(&l.released.get(..10).unwrap_or_default()), true)
        .field(
            "Google Play rating",
            play.map(|p| format!("{:.1} ★ ({} reviews) · [listing]({})", p.stars, p.reviews, p.url)).unwrap_or_else(|| "unavailable right now".into()),
            false,
        )
        .footer(CreateEmbedFooter::new("Apple App Store public lookup · ratings are Apple's, not the bot's"));
    if let Some(url) = &l.url {
        e = e.url(url);
    }
    e
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_listing_and_both_ratings() {
        let v = json!({"results": [{
            "trackName": "Silver Palace", "sellerName": "ELEMENTA GAMES PTE. LTD.",
            "formattedPrice": "Free", "releaseDate": "2026-12-10T08:00:00Z",
            "version": "1.0.2", "currentVersionReleaseDate": "2026-12-14T08:00:00Z",
            "averageUserRating": 3.7, "userRatingCount": 1656,
            "averageUserRatingForCurrentVersion": 3.9, "userRatingCountForCurrentVersion": 210,
            "trackViewUrl": "https://apps.apple.com/us/app/x/id1"
        }]});
        let l = parse(&v).unwrap();
        assert_eq!(l.rating_all, Some((3.7, 1656)));
        assert_eq!(l.rating_current, Some((3.9, 210)));
        assert_eq!(l.version, "1.0.2");
    }

    #[test]
    fn missing_ratings_are_none_not_errors() {
        let v = json!({"results": [{"trackName": "X", "version": "1.0"}]});
        let l = parse(&v).unwrap();
        assert_eq!(l.rating_all, None);
        assert_eq!(l.rating_current, None);
    }

    #[test]
    fn empty_results_is_an_error() {
        assert!(parse(&json!({"resultCount": 0, "results": []})).is_err());
    }

    #[test]
    fn parses_play_headline_rating_and_reviews() {
        let html = r#"<div role="img" aria-label="Rated 3.5 stars out of five stars"><span>3.5</span></div><div class="g1rdde">19.8K reviews</div>"#;
        let r = parse_play(html, PLAY_PACKAGE).unwrap();
        assert_eq!(r.stars, 3.5);
        assert_eq!(r.reviews, "19.8K");
    }

    #[test]
    fn play_page_without_rating_is_an_error() {
        assert!(parse_play("<html>not a listing</html>", PLAY_PACKAGE).is_err());
    }

    #[tokio::test]
    #[ignore] // network: cargo test -- --ignored --nocapture
    async fn live_play_rating() {
        let r = super::play_rating(&crate::sources::client().unwrap(), PLAY_PACKAGE).await.unwrap();
        println!("{r:?}");
        assert!(r.stars > 0.0);
    }

    #[tokio::test]
    #[ignore] // network: cargo test -- --ignored --nocapture
    async fn live_listing() {
        let l = super::fetch(&crate::sources::client().unwrap(), "com.elementagames.silverpalace.apple", "us").await.unwrap();
        println!("{l:#?}");
        assert!(l.rating_all.is_some());
    }
}
