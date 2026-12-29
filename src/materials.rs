//! `/materials`: what it costs to take an FGO servant from one ascension and skill level to another.
//! Atlas lists the price of every single step, so this adds up the steps in the asked range.
use serde_json::Value;
use std::collections::BTreeMap;

pub const MAX_ASCENSION: u8 = 4;
pub const MAX_SKILL: u8 = 10;
pub const MAX_APPENDS: u8 = 5;
/// Every servant has this many active skills.
const SKILLS: u64 = 3;

/// What to add up. Levels are "from → to"; an equal pair costs nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    pub ascension: (u8, u8),
    /// Applies to each of the three skills.
    pub skill: (u8, u8),
    /// How many append skills to include (0 to 5), each over `append`.
    pub appends: u8,
    pub append: (u8, u8),
}

impl Plan {
    /// Fills in the defaults (everything from the start to the maximum, no append skills) and
    /// refuses a range that goes backwards.
    pub fn new(
        ascension_from: Option<u8>,
        ascension_to: Option<u8>,
        skill_from: Option<u8>,
        skill_to: Option<u8>,
        appends: Option<u8>,
    ) -> Result<Self, String> {
        let ascension = (ascension_from.unwrap_or(0), ascension_to.unwrap_or(MAX_ASCENSION));
        let skill = (skill_from.unwrap_or(1), skill_to.unwrap_or(MAX_SKILL));
        if ascension.0 > ascension.1 || ascension.1 > MAX_ASCENSION {
            return Err(format!("Ascension must go upwards, between 0 and {MAX_ASCENSION}."));
        }
        if skill.0 < 1 || skill.0 > skill.1 || skill.1 > MAX_SKILL {
            return Err(format!("Skill level must go upwards, between 1 and {MAX_SKILL}."));
        }
        // Append skills use the asked skill range.
        Ok(Self { ascension, skill, appends: appends.unwrap_or(0).min(MAX_APPENDS), append: skill })
    }
}

/// A sum of materials and QP.
#[derive(Default, Debug, PartialEq)]
pub struct Cost {
    pub qp: u64,
    /// Keyed by (Atlas sort priority, item id) so items print in the game's order.
    items: BTreeMap<(i64, u64), (String, u64)>,
}

impl Cost {
    /// Adds the steps `from..to` of one Atlas material table, `times` over. The tables are keyed by
    /// the level being left: skill "1" is 1 → 2, and ascension "0" is 0 → 1.
    fn add(&mut self, table: &Value, (from, to): (u8, u8), times: u64) {
        if times == 0 {
            return;
        }
        for level in from..to {
            let step = &table[level.to_string().as_str()];
            self.qp += step["qp"].as_u64().unwrap_or(0) * times;
            for entry in step["items"].as_array().into_iter().flatten() {
                let item = &entry["item"];
                let key = (item["priority"].as_i64().unwrap_or(0), item["id"].as_u64().unwrap_or(0));
                let name = item["name"].as_str().unwrap_or("?").to_string();
                self.items.entry(key).or_insert((name, 0)).1 += entry["amount"].as_u64().unwrap_or(0) * times;
            }
        }
    }

    fn merge(&mut self, other: &Cost) {
        self.qp += other.qp;
        for (key, (name, n)) in &other.items {
            self.items.entry(*key).or_insert((name.clone(), 0)).1 += n;
        }
    }

    /// One line per item, then the QP. "Nothing needed" for an empty cost.
    pub fn lines(&self) -> String {
        let mut out: Vec<String> = self.items.values().map(|(name, n)| format!("{name} ×{n}")).collect();
        if self.qp > 0 {
            out.push(format!("QP {}", thousands(self.qp)));
        }
        if out.is_empty() { "Nothing needed".into() } else { out.join("\n") }
    }
}

/// The costs of a plan, by part and in total.
pub struct Totals {
    pub ascension: Cost,
    pub skills: Cost,
    pub appends: Cost,
    pub total: Cost,
}

/// Adds up `plan` for one Atlas "nice" servant record.
pub fn totals(servant: &Value, plan: Plan) -> Totals {
    let (mut ascension, mut skills, mut appends) = (Cost::default(), Cost::default(), Cost::default());
    ascension.add(&servant["ascensionMaterials"], plan.ascension, 1);
    skills.add(&servant["skillMaterials"], plan.skill, SKILLS);
    appends.add(&servant["appendSkillMaterials"], plan.append, u64::from(plan.appends));
    let mut total = Cost::default();
    for part in [&ascension, &skills, &appends] {
        total.merge(part);
    }
    Totals { ascension, skills, appends, total }
}

/// 12345678 -> "12,345,678".
fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn step(qp: u64, id: u64, priority: i64, name: &str, amount: u64) -> Value {
        json!({ "qp": qp, "items": [{ "item": { "id": id, "priority": priority, "name": name }, "amount": amount }] })
    }

    fn servant() -> Value {
        json!({
            "ascensionMaterials": { "0": step(1000, 7, 300, "Piece", 5), "1": step(2000, 7, 300, "Piece", 12) },
            "skillMaterials": { "1": step(100, 6, 100, "Gem", 2), "2": step(200, 6, 100, "Gem", 4) },
            "appendSkillMaterials": { "1": step(100, 6, 100, "Gem", 1) },
        })
    }

    #[test]
    fn adds_steps_in_range_for_all_three_skills() {
        let plan = Plan::new(Some(0), Some(2), Some(1), Some(3), None).unwrap();
        let t = totals(&servant(), plan);
        assert_eq!(t.ascension.lines(), "Piece ×17\nQP 3,000");
        assert_eq!(t.skills.lines(), "Gem ×18\nQP 900");
        assert_eq!(t.appends.lines(), "Nothing needed");
        assert_eq!(t.total.lines(), "Gem ×18\nPiece ×17\nQP 3,900");
    }

    #[test]
    fn append_skills_are_counted_only_when_asked() {
        let plan = Plan::new(Some(4), Some(4), Some(1), Some(2), Some(2)).unwrap();
        let t = totals(&servant(), plan);
        assert_eq!(t.ascension.lines(), "Nothing needed");
        assert_eq!(t.appends.lines(), "Gem ×2\nQP 200");
        assert_eq!(t.total.lines(), "Gem ×8\nQP 500");
    }

    #[test]
    fn defaults_to_the_full_range_and_refuses_backwards_ranges() {
        let plan = Plan::new(None, None, None, None, None).unwrap();
        assert_eq!((plan.ascension, plan.skill, plan.appends), ((0, 4), (1, 10), 0));
        assert!(Plan::new(Some(3), Some(1), None, None, None).is_err());
        assert!(Plan::new(None, None, Some(9), Some(2), None).is_err());
    }

    #[test]
    fn groups_thousands() {
        assert_eq!(thousands(5), "5");
        assert_eq!(thousands(1000), "1,000");
        assert_eq!(thousands(12345678), "12,345,678");
    }

    // Network test: cargo test materials::tests::live -- --ignored --nocapture
    #[tokio::test]
    #[ignore]
    async fn live() {
        let http = reqwest::Client::new();
        let v = crate::atlas::fetch_nice(&http, "NA", 2).await.unwrap().unwrap();
        let t = totals(&v, Plan::new(None, None, None, None, Some(1)).unwrap());
        println!("{}", t.total.lines());
        for part in [&t.ascension, &t.skills, &t.appends] {
            assert!(part.qp > 0 && !part.items.is_empty());
        }
    }
}
