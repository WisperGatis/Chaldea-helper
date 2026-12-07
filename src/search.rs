//! Shared autocomplete search used by /servant, /nikke, /student, /agent, /bd2, /genshin, /hsr, /resonator and /weapon.

pub trait Searchable {
    /// Normalized words (for prefix matching) and the normalized haystack (substring fallback).
    fn words(&self) -> &[String];
    fn haystack(&self) -> &str;
    fn name_norm(&self) -> &str;
    /// Higher = newer; used to order equally good matches.
    fn order(&self) -> u64;
}

/// Lowercases and drops everything that isn't a letter or digit, so "Ibuki-Douji" and
/// "ibuki douji" both become "ibukidouji". This lets users type loosely.
pub fn normalize(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

/// Splits text into words on anything non-alphanumeric, then normalizes each word.
pub fn words_of(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(normalize).collect()
}

/// Every whitespace-separated token must match the start of a word ("ibu" -> all Ibuki-Douji
/// variants, "anis summer" narrows it down). If nothing matches that way, fall back to substring
/// matching. Empty query -> newest entries.
pub fn search<'a, T: Searchable>(list: &'a [T], query: &str, limit: usize) -> Vec<&'a T> {
    // Normalize each typed word the same way the entries were normalized.
    let tokens: Vec<String> = query.split_whitespace().map(normalize).filter(|t| !t.is_empty()).collect();
    // `run` does one pass. by_word=true matches word starts; by_word=false matches anywhere.
    let run = |by_word: bool| -> Vec<&'a T> {
        let mut hits: Vec<&T> = list
            .iter()
            .filter(|s| {
                // Every token must match, so "anis summer" needs both words to hit.
                tokens.iter().all(|t| {
                    if by_word { s.words().iter().any(|w| w.starts_with(t.as_str())) } else { s.haystack().contains(t.as_str()) }
                })
            })
            .collect();
        // Sort: entries whose name starts with the first token come first, then newest first.
        hits.sort_by(|a, b| {
            let pa = tokens.first().map_or(true, |t| a.name_norm().starts_with(t.as_str()));
            let pb = tokens.first().map_or(true, |t| b.name_norm().starts_with(t.as_str()));
            pb.cmp(&pa).then(b.order().cmp(&a.order()))
        });
        hits
    };
    // Prefer word-prefix matches. Only if there are none, retry with plain substring matching
    // (so "bukid" can still find "Ibukidouji").
    let mut hits = run(true);
    if hits.is_empty() {
        hits = run(false);
    }
    // Discord caps autocomplete at 25 choices, so the caller passes the limit in.
    hits.truncate(limit);
    hits
}

/// Wraps an item that has a display name but no search fields of its own (for example the cached GBF
/// hits), so the shared `search` can rank it. `item` is handed back from the search results.
pub struct Keyed<'a, T> {
    pub item: &'a T,
    norm: String,
    words: Vec<String>,
}

impl<'a, T> Keyed<'a, T> {
    pub fn new(item: &'a T, name: &str) -> Self {
        Keyed { item, norm: normalize(name), words: words_of(name) }
    }
}

impl<T> Searchable for Keyed<'_, T> {
    fn words(&self) -> &[String] {
        &self.words
    }
    fn haystack(&self) -> &str {
        &self.norm
    }
    fn name_norm(&self) -> &str {
        &self.norm
    }
    fn order(&self) -> u64 {
        0
    }
}
