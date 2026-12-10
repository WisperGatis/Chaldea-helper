//! Curated /tier-list embeds pointing to the most reputable tier list for each supported game.
use serenity::builder::{CreateEmbed, CreateEmbedFooter};

/// One game's tier-list card. `key` is the game id used by /tier-list; the rest is shown
/// in the embed. `table` is a plain-text code block, and `extra_links` is a Markdown bullet list.
struct TierListInfo {
    key: &'static str,
    title: &'static str,
    url: &'static str,
    source: &'static str,
    colour: u32,
    image: &'static str,
    summary: &'static str,
    table: &'static str,
    extra_links: &'static str,
}

// The curated list. These are hand-written links and summaries, not fetched data, so they
// need manual updates when a source moves. Each entry's `key` must match the game id in
// commands.rs (the test at the bottom checks that every game has one).
const LISTS: &[TierListInfo] = &[
    TierListInfo {
        key: "fgo",
        title: "Fate/Grand Order — Tier List (AppMedia / GamePress)",
        url: "https://appmedia.jp/fategrandorder/96261",
        source: "AppMedia (JP) & GamePress (EN)",
        colour: 0xE5B93C,
        image: "https://static.atlasacademy.io/NA/CharaGraph/100100/100100b@2.png",
        summary: "Reference community tier lists for **Fate/Grand Order** (JP & NA).",
        table: "```\nMode              | Top Focus\n------------------+------------------------------------\nFarming (周回)     | 90++ looping, NP charge, multicore\nChallenge (高難易度)| Survivability, pierce invul, stall\nSupports          | Castoria, Koyanskaya, Oberon, Skadi\n```",
        extra_links: "• [AppMedia JP Tier List](https://appmedia.jp/fategrandorder/96261) *(most up-to-date for JP)*\n• [GamePress 5★ Tier List (EN)](https://grandorder.gamepress.gg/5-star-tier-list)\n• [Atlas Academy DB](https://apps.atlasacademy.io/db/)",
    },
    TierListInfo {
        key: "nikke",
        title: "GODDESS OF VICTORY: NIKKE — Tier List (Prydwen)",
        url: "https://www.prydwen.gg/nikke/tier-list",
        source: "Prydwen.gg",
        colour: 0xE84C3D,
        image: "https://cdn.prydwen.gg/images/socials/social_nikke.jpg",
        summary: "The most widely used **NIKKE** tier list by [Prydwen](https://www.prydwen.gg/nikke/tier-list), split by Burst I / II / III and game mode.",
        table: "```\nTier | Modes Rated\n-----+-------------------------------------------------\nSSS  | Story (Low & High Deficit), Bossing (Solo Raid)\nSS   | Campaign pushing, Interception, Union Raid\nS–A  | Niche / PvP Arena specialists\n```",
        extra_links: "• [Prydwen NIKKE Tier List](https://www.prydwen.gg/nikke/tier-list)\n• [NIKKE.gg Tier List](https://nikke.gg/tier-list/) *(great second opinion & investment guides)*",
    },
    TierListInfo {
        key: "bluearchive",
        title: "Blue Archive — Student Insights & Tier List",
        url: "https://bluearchive.gg/tier-list/",
        source: "BlueArchive.gg & SchaleDB / Midokuni",
        colour: 0x128AFA,
        image: "https://schaledb.com/images/raid/Boss_Portrait_EN0008_Lobby.png",
        summary: "Community **Blue Archive** ratings across Total Assault, Grand Assault, Missions and Tactical Challenge.",
        table: "```\nMode                | What Matters Most\n--------------------+-----------------------------------\nTotal / Grand Raid  | Boss armor, terrain mood, buffers\nMissions / Events   | Low-cost AoE & cycling\nTactical Challenge  | PvP season terrain & tank meta\n```",
        extra_links: "• [BlueArchive.gg Tier List](https://bluearchive.gg/tier-list/)\n• [SchaleDB (with Midokuni's Insights)](https://schaledb.com/student)\n• [Arona.AI Raid Analytics](https://arona.ai/)",
    },
    TierListInfo {
        key: "zzz",
        title: "Zenless Zone Zero — Tier List (Prydwen)",
        url: "https://www.prydwen.gg/zenless/tier-list",
        source: "Prydwen.gg",
        colour: 0xFF5521,
        image: "https://cdn.prydwen.gg/images/socials/social_zzz.jpg",
        summary: "The reference **Zenless Zone Zero** tier list by [Prydwen](https://www.prydwen.gg/zenless/tier-list), rated for endgame Shiyu Defense & Deadly Assault.",
        table: "```\nTier     | Roles Rated\n---------+---------------------------------------------\nT0–T0.5  | Apex (Crit DPS, Anomaly DPS, Stun, Support)\nT1–T1.5  | Meta (strong clears at M0)\nT2–T3    | Off-Meta / situational teams\n```",
        extra_links: "• [Prydwen ZZZ Tier List](https://www.prydwen.gg/zenless/tier-list)\n• [nanoka.cc ZZZ Database](https://zzz.nanoka.cc/)",
    },
    TierListInfo {
        key: "bd2",
        title: "Brown Dust 2 — PvE & PvP Tier List (DotGG)",
        url: "https://dotgg.gg/brown-dust-2/pve-tier-list/",
        source: "DotGG",
        colour: 0xF1C40F,
        image: "https://dotgg.gg/brown-dust-2/wp-content/uploads/sites/17/2023/09/Brown-Dust-2-Key-Art.webp",
        summary: "The most maintained **Brown Dust 2** tier list by [DotGG](https://dotgg.gg/brown-dust-2/pve-tier-list/), covering all costumes, Potentials and Bursts.",
        table: "```\nMode           | Focus\n---------------+---------------------------------------\nPvE / Story    | Wide AoE tiles, low SP, buffers\nFiend Hunter   | High chain count, weak-point coverage\nLast Night     | Total party damage & multi-hit\nMirror Wars    | PvP turn-1 burst, evasion & taunt\n```",
        extra_links: "• [DotGG PvE Tier List](https://dotgg.gg/brown-dust-2/pve-tier-list/)\n• [DotGG PvP Tier List](https://dotgg.gg/brown-dust-2/pvp-tier-list/)\n• [Brown Dust 2 Wiki](https://browndust2.miraheze.org/wiki/Costume_list)",
    },
    TierListInfo {
        key: "genshin",
        title: "Genshin Impact — Tier List & Guides (KQM / Genshin.gg / Game8)",
        url: "https://genshin.gg/tier-list/",
        source: "Genshin.gg, Game8 & KeqingMains",
        colour: 0x4CC2F1,
        image: "https://static.nanoka.cc/assets/gi/UI_Gacha_AvatarImg_Furina.webp",
        summary: "Top **Genshin Impact** community tier lists and theorycrafting guides for Spiral Abyss & Imaginarium Theater.",
        table: "```\nRole       | Benchmarks\n-----------+-------------------------------------------\nMain DPS   | On-field carry ceiling & team flexibility\nSub-DPS    | Off-field elemental application & damage\nSupport    | Buffs, healing, shielding & RES shred\n```",
        extra_links: "• [Genshin.gg Tier List](https://genshin.gg/tier-list/)\n• [Game8 Genshin Tier List](https://game8.co/games/Genshin-Impact/archives/297465)\n• [KeqingMains (KQM) Theorycraft Guides](https://keqingmains.com/)",
    },
    TierListInfo {
        key: "hsr",
        title: "Honkai: Star Rail — Tier List (Prydwen)",
        url: "https://www.prydwen.gg/star-rail/tier-list",
        source: "Prydwen.gg",
        colour: 0xC65BFF,
        image: "https://cdn.prydwen.gg/images/socials/social_hsr.jpg",
        summary: "The gold-standard **Honkai: Star Rail** tier list by [Prydwen](https://www.prydwen.gg/star-rail/tier-list), with separate ratings for every endgame mode.",
        table: "```\nEndgame Mode       | Roles Rated\n-------------------+-----------------------------------\nMemory of Chaos    | DPS, Sub-DPS, Amplifier, Sustain\nPure Fiction       | AoE / wave-clear specialists\nApocalyptic Shadow | Toughness break & boss burst\n```",
        extra_links: "• [Prydwen HSR Tier List](https://www.prydwen.gg/star-rail/tier-list)\n• [nanoka.cc HSR Database](https://hsr.nanoka.cc/)",
    },
    TierListInfo {
        key: "wuwa",
        title: "Wuthering Waves — Tier List (Prydwen)",
        url: "https://www.prydwen.gg/wuthering-waves/tier-list",
        source: "Prydwen.gg",
        colour: 0x55FFB5,
        image: "https://cdn.prydwen.gg/images/socials/social_ww.jpg",
        summary: "The reference **Wuthering Waves** tier list by [Prydwen](https://www.prydwen.gg/wuthering-waves/tier-list), covering Tower of Adversity & Whimpering Wastes.",
        table: "```\nEndgame Mode      | Roles Rated\n------------------+------------------------------------\nTower of Adversity| Main DPS, Hybrid/Sub-DPS, Support\nWhimpering Wastes | Multi-wave AoE & quickswap teams\nTier Scale        | T0 (Apex) → T0.5 → T1 → T2 → T3\n```",
        extra_links: "• [Prydwen WuWa Tier List](https://www.prydwen.gg/wuthering-waves/tier-list)\n• [nanoka.cc WuWa Database](https://ww.nanoka.cc/)",
    },
    TierListInfo {
        key: "arknights",
        title: "Arknights — Operator Tier List & Guides",
        url: "https://game8.co/games/Arknights/archives/269719",
        source: "Game8 / Arknights Wiki / PRTS",
        colour: 0x35B5FF,
        image: "https://arknights.wiki.gg/images/thumb/Arknights_logo.png/800px-Arknights_logo.png",
        summary: "Community **Arknights** operator rankings and mastery/module references across General Content, Integrated Strategies (IS) and Contingency Contract (CC).",
        table: "```\nMode                    | What Matters Most\n------------------------+-------------------------------------\nGeneral / Story / Event | Laneholders, burst DPS, flagbearers\nIntegrated Strategies   | Low-hope carries & versatile E1/E2\nContingency Contract    | High-risk CC, debuffs & burst cycles\n```",
        extra_links: "• [Game8 Arknights Tier List](https://game8.co/games/Arknights/archives/269719)\n• [Arknights Wiki (wiki.gg)](https://arknights.wiki.gg/wiki/Operator/6-star)\n• [PRTS Wiki (CN)](https://prts.wiki/)",
    },
    TierListInfo {
        key: "endfield",
        title: "Arknights: Endfield — Tier List (Prydwen)",
        url: "https://www.prydwen.gg/arknights-endfield/tier-list",
        source: "Prydwen.gg & Endfield.gg",
        colour: 0xFF7100,
        image: "https://cdn.prydwen.gg/images/socials/social_endfield.jpg",
        summary: "The reference **Arknights: Endfield** tier list by [Prydwen](https://www.prydwen.gg/arknights-endfield/tier-list), rating Damage, Enabler and Buffer roles.",
        table: "```\nEndgame Mode     | Roles Rated\n-----------------+-------------------------------------\nEchoes of War    | Damage, Enabler, Buffer\nUmbral Monument  | Full team synergies & hypercarries\nTier Scale       | T0 (Apex) → T0.5 → T1 → T1.5 → T2\n```",
        extra_links: "• [Prydwen Endfield Tier List](https://www.prydwen.gg/arknights-endfield/tier-list)\n• [Prydwen Team Tier List](https://www.prydwen.gg/arknights-endfield/team-tier-list)\n• [Endfield.gg Tier List (DotGG)](https://endfield.gg/tier-list/)",
    },
    TierListInfo {
        key: "azurlane",
        title: "Azur Lane — EN Community Tier List (ECTL)",
        url: "https://slaimuda.github.io/ectl/",
        source: "EN Community Tier List (ECTL)",
        colour: 0x2B90FF,
        image: "https://raw.githubusercontent.com/AzurAPI/azurapi-js-setup/master/images/skins/068/Default/image.nobg.png",
        summary: "The gold-standard **Azur Lane** tier list maintained by the [EN Community Tier List](https://slaimuda.github.io/ectl/) team, with recommended gear loadouts for every ship.",
        table: "```\nTier     | Fleet Roles Rated\n---------+----------------------------------------------\nTEX      | Meta-defining UR / DR carries & buffers\nT0–T1    | Endgame Ch.14–15 & Operation Siren staples\nT2–T4    | Solid / niche ships & faction fleet fillers\n```",
        extra_links: "• [EN Community Tier List (ECTL)](https://slaimuda.github.io/ectl/)\n• [Samheart's Equipment & Fleet Guide](https://samheart564.github.io/ECGC/equipment)\n• [Azur Lane Wiki (Koumakan)](https://azurlane.koumakan.jp/wiki/Azur_Lane_Wiki)",
    },
    TierListInfo {
        key: "nte",
        title: "Neverness to Everness (NTE) — Tier List (Prydwen)",
        url: "https://www.prydwen.gg/neverness-to-everness/tier-list",
        source: "Prydwen.gg",
        colour: 0xFF4F9A,
        image: "https://cdn.prydwen.gg/images/socials/social_nte.jpg",
        summary: "The reference **Neverness to Everness (NTE)** tier list by [Prydwen](https://www.prydwen.gg/neverness-to-everness/tier-list), split by Damage, Hybrid and Support roles.",
        table: "```\nTier     | Roles Rated\n---------+----------------------------------------------\nT0–T0.5  | Apex (Damage, Hybrid, Support at A0)\nT1–T1.5  | Strong endgame performers & niche cores\nT2–T3    | Situational / high-awakening picks\n```",
        extra_links: "• [Prydwen NTE Tier List](https://www.prydwen.gg/neverness-to-everness/tier-list)\n• [Prydwen NTE Team Tier List](https://www.prydwen.gg/neverness-to-everness/team-tier-list)\n• [nanoka.cc NTE Database](https://nte.nanoka.cc/)",
    },
    TierListInfo {
        key: "limbus",
        title: "Limbus Company — Identity & E.G.O Tier List (Prydwen)",
        url: "https://www.prydwen.gg/limbus-company/tier-list",
        source: "Prydwen.gg & Limbus Wiki",
        colour: 0xB81D24,
        image: "https://cdn.prydwen.gg/images/socials/social_limbus.jpg",
        summary: "The reference **Limbus Company** Identity & E.G.O tier list by [Prydwen](https://www.prydwen.gg/limbus-company/tier-list), covering Refraction Railway, Mirror Dungeon and Story.",
        table: "```\nTier  | Evaluation Focus\n------+-------------------------------------------------\nS     | Top clashers, status anchors (Sinking/Bleed/Burn)\nA     | Strong generalist & archetype core Identities\nB–C   | Situational / Support Passive bench units\n```",
        extra_links: "• [Prydwen Limbus Tier List](https://www.prydwen.gg/limbus-company/tier-list)\n• [Prydwen E.G.O Tier List](https://www.prydwen.gg/limbus-company/ego-tier-list)\n• [Limbus Company Wiki (wiki.gg)](https://limbuscompany.wiki.gg/)",
    },
    TierListInfo {
        key: "r1999",
        title: "Reverse: 1999 — Arcanist Tier List (Prydwen)",
        url: "https://www.prydwen.gg/re1999/tier-list",
        source: "Prydwen.gg",
        colour: 0xC89B3C,
        image: "https://static.wikia.nocookie.net/reverse1999/images/2/2d/Druvis_III.png/revision/latest/scale-to-width-down/400",
        summary: "The go-to **Reverse: 1999** tier list by [Prydwen](https://www.prydwen.gg/re1999/tier-list), including Euphoria upgrades and Psychube recommendations.",
        table: "```\nTier   | Roles Rated\n-------+------------------------------------------------\nS+ / S | Top DPS, Support & Survival (Limbo / Mane's)\nA+ / A | Strong Afflatus / Follow-Up / Poison / Burn cores\nB–C    | Early-game carries & situational picks\n```",
        extra_links: "• [Prydwen Reverse: 1999 Tier List](https://www.prydwen.gg/re1999/tier-list)\n• [Prydwen Psychube Cheat Sheet](https://www.prydwen.gg/re1999/guides/psychube-cheat-sheet)\n• [Reverse: 1999 Wiki](https://reverse1999.fandom.com/wiki/Reverse:_1999_Wiki)",
    },
    TierListInfo {
        key: "pgr",
        title: "Punishing: Gray Raven — Meta Teams & Tier List (Gray Ravens)",
        url: "https://grayravens.com/wiki/PGR_Roadmap",
        source: "Gray Ravens Wiki",
        colour: 0xE63946,
        image: "https://static.wikia.nocookie.net/punishing-gray-raven/images/b/b9/Alisa_-_Echo.png/revision/latest/scale-to-width-down/542",
        summary: "The authoritative **Punishing: Gray Raven** resource by [Gray Ravens](https://grayravens.com/wiki/Characters), organized by Elemental Team (Physical, Fire, Ice, Lightning, Dark, Void) for War Zone & Phantom Pain Cage.",
        table: "```\nElement  | Standard Team Structure\n---------+----------------------------------------------\nAll      | Attacker + Tank (Shred) + Amplifier (Buff)\nEndgame  | War Zone (wave clear) & Pain Cage (boss burst)\nNote     | PGR is team-based — latest S-Rank per role leads\n```",
        extra_links: "• [Gray Ravens Characters & Builds](https://grayravens.com/wiki/Characters)\n• [Gray Ravens Global Roadmap](https://grayravens.com/wiki/PGR_Roadmap)\n• [PGR Fandom Wiki](https://punishing-gray-raven.fandom.com/wiki/Punishing:_Gray_Raven_Wiki)",
    },
    TierListInfo {
        key: "umamusume",
        title: "Umamusume: Pretty Derby — Tier List & Guides (GameTora / GameWith)",
        url: "https://gametora.com/umamusume",
        source: "GameTora & GameWith",
        colour: 0xEE6DCB,
        image: "https://static.dotgg.gg/umamusume/characters/special-week.v-001.webp",
        summary: "Top **Umamusume: Pretty Derby** databases and Support Card / Champions Meeting tier lists.",
        table: "```\nCategory        | What Matters Most\n----------------+---------------------------------------\nSupport Cards   | Speed / Stamina / Wit SSRs & Race Bonus\nChampions Meet  | Track distance, surface & unique skills\nTeam Trials     | Consistent skill activations & stats\n```",
        extra_links: "• [GameTora Umamusume Database](https://gametora.com/umamusume)\n• [GameWith JP Support Tier List](https://gamewith.jp/uma-musume/article/show/260740)\n• [Umamusume DotGG](https://umamusume.dotgg.gg/)",
    },
    TierListInfo {
        key: "gfl2",
        title: "Girls' Frontline 2: Exilium — Tier List (GFL2 Help / Prydwen)",
        url: "https://gfl2.help/en/tier-list",
        source: "GFL2 Help & Prydwen.gg",
        colour: 0xD99B26,
        image: "https://gfl2.help/ump.png",
        summary: "Community **Girls' Frontline 2: Exilium** T-Doll rankings by [GFL2 Help](https://gfl2.help/en/tier-list) and [Prydwen](https://www.prydwen.gg/gfl-exilium/tier-list), covering Gunsmoke Frontline, Peak Value Assessment and Bossing.",
        table: "```\nTier     | Roles & Archetypes\n---------+----------------------------------------------\nT0–T0.5  | Burn, Freeze, Corrosion & Hydro core carries\nT1–T1.5  | Strong elemental supports & stability breakers\nT2–T3    | Early-game staples & niche flex picks\n```",
        extra_links: "• [GFL2 Help Tier List](https://gfl2.help/en/tier-list)\n• [Prydwen GFL2 Tier List](https://www.prydwen.gg/gfl-exilium/tier-list)\n• [GFL2 Help Character & Weapon DB](https://gfl2.help/en/characters)",
    },
    TierListInfo {
        key: "e7",
        title: "Epic Seven — PvP & PvE Tier List (Epic7DB / Gacha.gg)",
        url: "https://epic7db.com/tier-list",
        source: "Epic7DB & Gacha.gg",
        colour: 0x6C5CE7,
        image: "https://epic7db.com/images/heroes/abigail.webp",
        summary: "Reference **Epic Seven** hero rankings across RTA (World Arena), Guild War, Arena and PvE Hunts/Expeditions.",
        table: "```\nMode         | What Matters Most\n-------------+------------------------------------------\nRTA / Arena  | Speed contesting, anti-cleave, ML5 bruisers\nGuild War    | Consistent 3v3 offense & defense cores\nPvE / Hunts  | Wyvern / Rift one-shots & Expedition teams\n```",
        extra_links: "• [Epic7DB Tier List & Fribbels Data](https://epic7db.com/tier-list)\n• [Gacha.gg Epic Seven Tier List](https://www.gacha.gg/epic-seven/tier-list)\n• [CeciliaBot E7 Tools](https://ceciliabot.github.io/)",
    },
    TierListInfo {
        key: "gbf",
        title: "Granblue Fantasy — Character Tier List (GBF Wiki / GameWith)",
        url: "https://gbf.wiki/Character_Tier_List",
        source: "GBF Wiki & GameWith JP",
        colour: 0x3498DB,
        image: "https://siero-img.s3-us-west-2.amazonaws.com/characters/detail/3040001000_01.png",
        summary: "The canonical **Granblue Fantasy** SSR ratings from [GBF Wiki](https://gbf.wiki/Character_Tier_List) & [GameWith](https://xn--bck3aza1a2if6kra4ee0hf.gamewith.jp/article/show/20722), split by Racing, Full Auto and High Difficulty.",
        table: "```\nRating    | Content Focus\n----------+---------------------------------------------\n10.0      | Core Grands, 150 Eternals & Evokers\n9.5–9.9   | Top Guild War (GW) burst, FA & HL staples\n9.0–9.4   | Solid elemental specialists & flex units\n```",
        extra_links: "• [GBF Wiki Character Tier List](https://gbf.wiki/Character_Tier_List)\n• [GameWith JP Tier List](https://xn--bck3aza1a2if6kra4ee0hf.gamewith.jp/article/show/20722)\n• [Granblue.team Grid Builder](https://granblue.team/)",
    },
    TierListInfo {
        key: "morimens",
        title: "Morimens — Awakener Tier List (Game.Guide)",
        url: "https://www.game.guide/morimens-tier-list",
        source: "Game.Guide",
        colour: 0x6B4E9B,
        image: "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/3052450/header.jpg",
        summary: "Community **Morimens** Awakener rankings. [Game.Guide](https://www.game.guide/morimens-tier-list) takes the median of several tier lists.",
        table: "```\nWhat to compare | Why\n----------------+--------------------------------\nRealm           | Chaos, Aequor, Caro, Ultra\nRole            | Assault, Warden, Chorus\nDate            | Rankings shift with each version\n```",
        extra_links: "• [Game.Guide Tier List](https://www.game.guide/morimens-tier-list)\n• [SKeyDB Database](https://skeydb.com/database)\n• [Morimens Wiki](https://morimens.fandom.com/wiki/Morimens_Wiki)",
    },
];

/// Builds the tier-list embed for `game`. Returns `None` if we have no entry for that game.
pub fn embed_for(game: &str) -> Option<CreateEmbed> {
    let info = LISTS.iter().find(|t| t.key == game)?;
    // Body = summary, then the table, then the links section. Title links to the live list.
    Some(
        CreateEmbed::new()
            .title(info.title)
            .url(info.url)
            .description(format!("{}\n\n{}\n**Links**\n{}", info.summary, info.table, info.extra_links))
            .colour(info.colour)
            .image(info.image)
            .footer(CreateEmbedFooter::new(format!("Click the title to open the live tier list · {}", info.source))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_game_has_a_tier_list() {
        for g in [
            "fgo", "nikke", "bluearchive", "zzz", "bd2", "genshin", "hsr", "wuwa",
            "arknights", "endfield", "azurlane", "nte", "limbus", "r1999", "pgr", "umamusume",
            "gfl2", "e7", "gbf", "morimens",
        ] {
            assert!(embed_for(g).is_some(), "missing tier list for {g}");
        }
    }
}
