//! Shared autocomplete search used by /servant, /nikke, /student, /agent, /bd2, /genshin, /hsr, /resonator and /weapon.

pub trait Searchable {
    /// Normalized words (for prefix matching) and the normalized haystack (substring fallback).
    fn words(&self) -> &[String];
    fn haystack(&self) -> &str;
    fn name_norm(&self) -> &str;
    /// Higher = newer; used to order equally good matches.
    fn order(&self) -> u64;
}

pub fn normalize(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

pub fn words_of(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(normalize).collect()
}

/// Every whitespace-separated token must match the start of a word ("ibu" -> all Ibuki-Douji
/// variants, "anis summer" narrows it down). If nothing matches that way, fall back to substring
/// matching. Empty query -> newest entries.
pub fn search<'a, T: Searchable>(list: &'a [T], query: &str, limit: usize) -> Vec<&'a T> {
    let tokens: Vec<String> = query.split_whitespace().map(normalize).filter(|t| !t.is_empty()).collect();
    let run = |by_word: bool| -> Vec<&'a T> {
        let mut hits: Vec<&T> = list
            .iter()
            .filter(|s| {
                tokens.iter().all(|t| {
                    if by_word { s.words().iter().any(|w| w.starts_with(t.as_str())) } else { s.haystack().contains(t.as_str()) }
                })
            })
            .collect();
        hits.sort_by(|a, b| {
            let pa = tokens.first().map_or(true, |t| a.name_norm().starts_with(t.as_str()));
            let pb = tokens.first().map_or(true, |t| b.name_norm().starts_with(t.as_str()));
            pb.cmp(&pa).then(b.order().cmp(&a.order()))
        });
        hits
    };
    let mut hits = run(true);
    if hits.is_empty() {
        hits = run(false);
    }
    hits.truncate(limit);
    hits
}
