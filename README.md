# Chaldea Helper ✨

A 24/7 Discord bot written in Rust that tells you when a **Fate/Grand Order JP** update shows up.

It watches these every *X* hours:

1. **FGO JP (App Store)** (on by default): store version and release notes from Apple's public lookup API (`com.aniplex.fategrandorder`, JP store).
2. **Atlas Academy `/info`** (on by default): the official JP master-data version, so you know when the game's data updates too.

3. **NIKKE (global/NA)**: store version and release notes from Apple's public lookup API (on by default).
4. **Morimens**: store version and release notes from the same API, US store (on by default).
5. **Silver Palace**: store version and release notes from the same API, US store (on by default; `SILVER_PALACE_CHECK=false` to turn off).

When a version changes, the bot posts an embed in your channel (optionally pinging a role). The first run only records a baseline, so there is no spam on startup. Last-seen versions are kept in `state.json`, so restarts are safe.

## `/config` — per-server settings (Manage Server required)
Each server can choose where its alerts go and which games it follows, without touching the bot's `.env`.
- **`/config channel [channel]`** — send this server's alerts to a channel (defaults to the current one)
- **`/config track <game> [channel]`** — start alerts for `FGO JP`, `NIKKE`, `Arknights`, `Genshin`, `HSR`, `ZZZ`, `HI3`, `Morimens`, `Silver Palace`, `Neverness to Everness`, `Reverse: 1999`, `Punishing: Gray Raven`, `Umamusume`, `Girls' Frontline 2`, `Path to Nowhere`, `Epic Seven`, `Brown Dust 2`, `Granblue Fantasy`, `Wuthering Waves`, `Limbus Company`, `Arknights: Endfield`, `Blue Archive` or `Azur Lane` (updates, events, notices/banners and resets where the game has them). Give `channel` to send that game somewhere other than the alert channel. Run it again without `channel` to move the game back
- **`/config untrack <game>`** — stop alerts for a game
- **`/config ping [role]`** — mention a role in this server's alerts (leave the role empty to clear)
- **`/config show`** — show the alert channel, ping role, tracked games and birthday setting
- **`/config birthdays <enabled> [channel]`** — daily character birthdays (see below)

A game has one channel per server, and several games can share one. The ping role is the same in every channel.

If Discord or the network fails while an alert is going out, the bot tries the channels that missed it again after 30 seconds, 2 minutes and 10 minutes. These retries are lost if the bot restarts. A channel Discord refuses (deleted, or missing permission) is not retried.

Settings are saved in `guilds.json`, next to `state.json`. The bot needs permission to send messages and embeds in the chosen channel. To ping a role that isn't set to "allow anyone to @mention", the bot also needs the "Mention @everyone, @here and All Roles" permission in that channel. Alerts still depend on the bot's own switches: a game that is turned off in `.env` (for example `NIKKE_CHECK=false` or `RESET_GAMES` without `nikke`) won't be sent to any server.

## Character birthdays

Off by default. `/config birthdays enabled:True` posts the day's birthdays for the games the server tracks, in each game's channel or in the `channel` you give. Leaving `channel` empty goes back to the game channels. No role is pinged.

Games: **Blue Archive** (SchaleDB), **Umamusume** and **Silver Palace** (for the characters whose birthday the data lists). NIKKE is not included: its data source has no birthdays.

A day is a Japan calendar day, so posts go out from 15:00 UTC. If you turn birthdays on after that day's post, the first one comes the next day. 29 February birthdays are posted on the 28th in other years. Needs `ENABLE_COMMANDS` (on by default). The days already posted are saved in `birthdays.json`, next to `state.json`.

## `/today`

One private summary of your games: the next daily reset (FGO JP, NIKKE, Morimens), events ending within 48 hours or starting within 24, active redeem codes and today's birthdays. It covers the games you follow with `/watch`. If you follow none, it uses the games the server tracks. Add `game` to see just one. A game only shows what the bot has data for, and a long list is cut to fit one message.

## `/watch` — personal event and reset reminders

Use **`/watch reset-add <game> [hours_before]`** for a DM at each daily reset of FGO JP, NIKKE or Morimens, or up to 23 hours before it. **`/watch reset-remove <game>`** stops it. Run `reset-add` again to change the lead time. These follow the operator's `RESET_REMINDERS`, `RESET_GAMES` and reset time settings, and a reminder more than an hour late is skipped.

Use **`/watch add <game>`** to receive a private DM when a scheduled event or banner period starts and 24 hours before it ends. **`/watch list`** shows your subscriptions; **`/watch remove <game>`** stops one. All replies are private. The bot must be able to DM you, and reminders arrive on its next polling tick. Games are the same 11 covered by `/events`; some games' entries are banner or version windows rather than every in-game event. Existing events are baselined when you subscribe, so you only receive reminders for later starts and endings. Subscriptions are saved in `watches.json` next to `state.json` and require event alerts to be enabled.

## `/redeem-code <game>`
Lists the game's codes first seen by the bot in the last 7 days. If there are none, it lists the codes still listed as active. New codes are also announced to the env channel and to servers that follow the game. Codes that are already active on the first check are recorded without an announcement. Codes the bot finds are saved in `codes.json`, so each one is announced once.

| Game | Source (all unofficial or community-run) | Says what a code gives |
|---|---|---|
| NIKKE | BlablaLink feed through `nikke-api.pages.dev` | no |
| Genshin Impact, Honkai: Star Rail, Zenless Zone Zero, Honkai Impact 3rd | [hoyo-codes](https://github.com/seriaati/hoyo-codes) | mostly |
| Wuthering Waves | [community wiki](https://wutheringwaves.wiki.gg/wiki/Redemption_Code) | yes |
| Arknights: Endfield | [Talos Ledger](https://talos-ledger.pages.dev/codes/) | yes |

A source can lag behind the game, so a listed code may already have expired. There is no code source for the other games yet.

## Event alerts and `/events`

Games with dated events get two alerts per event, sent to the channels that follow the game:
- **When it starts.** "FGO JP: event started" or "Arknights: event started".
- **24 hours before it ends.** "event ends within 24h".

`/events` lists what is running right now, grouped by game. It takes an optional `game` to show one game only.

Games covered now (`EVENT_GAMES`, default `fgo,arknights,morimens,genshin,hsr,wuwa,limbus,endfield,bluearchive,azurlane,nikke`):
- **FGO JP:** main event quests from Atlas Academy's master-data export (`nice_event.json`), in Japanese. The export is downloaded only when Atlas reports a new JP version, which usually means the game was just patched, and at least once a day. Open-ended quests (Atlas uses 2030-01-01 as their end) are skipped, since they have no end to warn about.
- **Arknights:** activities from the English game data (`activity_table.json`), refetched daily.
- **Morimens:** the dated sections of the official Steam announcements (times written in UTC+8), refetched daily.
- **Genshin Impact, Honkai: Star Rail, Wuthering Waves, Limbus Company, Arknights: Endfield, Blue Archive, Azur Lane, NIKKE:** the dated periods from the same wiki and news lists that `/banner` reads, refetched daily. These are banner or version windows rather than every in-game event, and an entry with no end date is skipped. Wiki dates are whole days, so a window runs to the end of its last day (UTC). The alerts still say "event started" and "event ends within 24h".

Event data is cached in `events.json`, next to `state.json`. The first fetch for a game records what is already running without announcing it, so a restart doesn't spam. Upcoming events still alert when they start. The bot checks on its poll interval, so a start alert can arrive up to one interval late. Event times are shown in each reader's timezone.

Not covered yet: Zenless Zone Zero and Honkai Impact 3rd (no dated schedule source wired up yet), maintenance windows for games other than the five below, and "last day to spend event currency" alerts. Those need a schedule source per game.

## Maintenance and banner alerts (Genshin, HSR, ZZZ, HI3, Morimens)

The bot reads HoYoLAB's official Notices feed for Genshin Impact, Honkai: Star Rail, Zenless Zone Zero and Honkai Impact 3rd. A new post alerts the channels that follow the game when its title mentions **maintenance**, a **warp** (HSR's banner posts are titled "Event Warp: Phase I/II"), a **banner**, or, for ZZZ only, a **channel** ("V3.4 Limited-Time Channels") or **signal search**. Each alert links to the notice.

Morimens uses its official Steam announcements instead, and also alerts on **new awakener** titles.

The HI3 "warp" keyword also matches its update announcements (for example "Flickers of a Spacetime Warp v8.3 Update Announcement"), so those can alert too.

The first check after startup only records the current posts, so nothing is sent for old notices. Posts older than seven days are never alerted on. Seen links are kept in `notices.json`, next to `state.json`.

Set `NOTICE_ALERTS=false` to turn this off (default `true`). Other HoYoverse games (such as Tears of Themis) are not covered yet.

Set `EVENT_ALERTS=false` to turn all of this off. `FGO_EVENTS` still works as the older name. The old `fgo_events.json` is read once to carry over state, after which it can be deleted.

## Daily reset reminders

At each game's daily reset the bot posts "🌅 daily reset!" with a short checklist, so you never miss a day of rewards. Optionally it also warns *before* reset (`RESET_WARN_MINUTES=60`). Times use Discord timestamps, so everyone sees them in their own timezone.

| Game | Default reset (UTC) | Notes |
|---|---|---|
| FGO JP | `19:00` | 04:00 JST |
| NIKKE | `19:00` | Same time as FGO JP. That's 20:00 in Zurich in winter and 21:00 in summer. Override with `NIKKE_RESET_UTC` if it ever changes |
| Morimens | `01:00` | 09:00 server time (UTC+8). The hour comes from community sources, so check the in-game countdown. Override with `MORIMENS_RESET_UTC` |

Set `RESET_GAMES=fgo` (or `nikke`, `morimens`, comma-separated) to limit it, or `RESET_REMINDERS=false` to turn it off.

## Security: no tokens in the repo

The bot token is read **only** from the `DISCORD_TOKEN` environment variable (or a local `.env`, which is git-ignored). `.env.example` has no secrets. If a token ever leaks, reset it in the Discord Developer Portal.

## Adding the bot to a server

The bot is one Discord application, so every server installs the same bot with an invite link. Replace `APP_ID` with the Application ID from the Developer Portal (General Information):

```
https://discord.com/oauth2/authorize?client_id=APP_ID&scope=bot+applications.commands&permissions=18432
```

`18432` grants Send Messages and Embed Links. When the bot joins, it posts a short setup hint in the server's system channel. Then, in the server, a member with **Manage Server** runs `/config channel`, `/config track fgo`, `/config track nikke`, `/config track arknights`, `/config track genshin` or `/config track hsr`, and optionally `/config ping`. Commands are registered globally, so they work in every server the bot is in without per-server setup. If the bot is removed from a server, its settings are deleted.

To make the bot installable by anyone, enable **Guild Install** in the Developer Portal under **Installation** with the scopes `bot` and `applications.commands` and the permissions above. The invite link above is then the install link.

## Setup

1. Create an application at <https://discord.com/developers/applications>, add a **Bot**, copy its token.
2. Invite it to your server with the `bot` and `applications.commands` scopes and **Send Messages** + **Embed Links** permissions (see [Adding the bot to a server](#adding-the-bot-to-a-server)).
3. Enable Developer Mode in Discord, right-click the target channel → **Copy Channel ID**.
4. Configure:

```bash
cp .env.example .env   # then edit it
```

| Variable | Required | Meaning |
|---|---|---|
| `DISCORD_TOKEN` | yes | Bot token |
| `DISCORD_CHANNEL_ID` | no | Optional extra channel that gets every alert (for the operator). Servers normally set their own channel with `/config channel`. |
| `DISCORD_DM_USER_IDS` | no | Optional comma-separated user IDs to DM every alert (right-click yourself → Copy User ID). You must share a server with the bot and allow DMs from server members. |
| `FGO_CHECK` | no | Default `true`. Watch the official FGO JP App Store listing via Apple's lookup API |
| `FGO_BUNDLE_ID`, `FGO_STORE_COUNTRY` | no | Default `com.aniplex.fategrandorder` and `jp` |
| `CHECK_INTERVAL_HOURS` | no | Default `3` (decimals OK) |
| `ATLAS_CHECK` | no | Default `true` |
| `ENABLE_COMMANDS` | no | Default `true`. Enables `/search`, `/ptn`, `/servant`, `/materials`, `/nikke`, `/student`, `/agent`, `/bd2`, `/genshin`, `/hi3`, `/hsr`, `/resonator`, `/arknights`, `/endfield`, `/azurlane`, `/nte`, `/detective`, `/morimens`, `/weapon`, `/tier-list`, `/patch-notes`, `/revenue`, `/events`, `/today` and `/config` (keeps a gateway connection open) |
| `NIKKE_CHECK` | no | Default `true` |
| `MORIMENS_CHECK`, `MORIMENS_BUNDLE_ID`, `MORIMENS_STORE_COUNTRY` | no | Default `true`, `com.qookkagames.z1.hk` and `us` |
| `SILVER_PALACE_CHECK`, `SILVER_PALACE_BUNDLE_ID`, `SILVER_PALACE_STORE_COUNTRY` | no | Default `true`, `com.elementagames.silverpalace.apple` and `us` |
| `NTE_`, `R1999_`, `PGR_`, `UMA_`, `GFL2_`, `PTN_`, `E7_`, `BD2_`, `GBF_` + `CHECK`, `BUNDLE_ID`, `STORE_COUNTRY` | no | Version alerts from the App Store for each game. `CHECK` defaults to `true`. Defaults: `com.hottagames.nte`, `com.bluepoch.m.en.reverse1999.ios`, `com.kurogame.punishing.grayraven.en`, `com.cygames.umamusume`, `com.Sunborn.SnqxExilium.Glo`, `com.zy.wqmt.global`, `com.stove.epic7.ios`, `com.neowizgames.game.browndust2ios`, `jp.co.cygames.gbf` (store `us`, except GBF `jp`) |
| `EVENT_ALERTS`, `EVENT_GAMES` | no | Default `true` and `fgo,arknights,morimens,genshin,hsr,wuwa,limbus,endfield,bluearchive,azurlane,nikke`. Event start and ending-soon alerts, see *Event alerts and `/events`* |
| `NOTICE_ALERTS` | no | Default `true`. Genshin, HSR, ZZZ, HI3 and Morimens maintenance and banner alerts, see *Maintenance and banner alerts* |
| `NIKKE_API_URL` | no | Default `https://nikke-api.pages.dev` (data source for `/nikke`) |
| `SCHALEDB_URL` | no | Default `https://schaledb.com` (data source for `/student`) |
| `ZZZ_API_URL` | no | Default `https://static.nanoka.cc` (data source for `/agent` & `/weapon zzz`) |
| `BD2_API_URL` | no | Default `https://api.dotgg.gg` (data source for `/bd2`) |
| `GENSHIN_API_URL` | no | Default `https://static.nanoka.cc` (data source for `/genshin` & `/weapon genshin`) |
| `HI3_API_URL` | no | Default `https://honkaiimpact3.fandom.com/api.php` (data source for `/hi3` and `/weapon hi3`) |
| `HSR_API_URL` | no | Default `https://static.nanoka.cc` (data source for `/hsr` & `/weapon hsr`) |
| `WUWA_API_URL` | no | Default `https://static.nanoka.cc` (data source for `/resonator` & `/weapon wuwa`) |
| `ARKNIGHTS_API_URL` | no | Default `ArknightsAssets/ArknightsGamedata` EN excel base URL (data source for `/arknights`) |
| `ARKNIGHTS_IMG_URL` | no | Default `yuanyan3060/ArknightsGameResource` base URL (icons & portraits for `/arknights`) |
| `ENDFIELD_API_URL` | no | Default `https://api.dotgg.gg` (data source for `/endfield` & `/weapon endfield`) |
| `AZURLANE_API_URL` | no | Default `AzurAPI/azurapi-js-setup` base URL (data source for `/azurlane` & `/weapon azurlane`) |
| `SILVER_PALACE_DATA_URL` | no | Default `https://raw.githubusercontent.com/mc-ctrl/SilverPalaceWiki/main` (data source for `/detective`) |
| `NTE_API_URL` | no | Default `https://static.nanoka.cc` (data source for `/nte` & `/weapon nte`) |
| `RESET_REMINDERS`, `RESET_GAMES`, `FGO_RESET_UTC`, `NIKKE_RESET_UTC`, `MORIMENS_RESET_UTC`, `RESET_WARN_MINUTES` | no | See *Daily reset reminders* |
| `NIKKE_CODES` | no | Default `true`. Announce newly active NIKKE redeem codes to the env channel and to servers that follow NIKKE. Also needed for `/redeem-code`'s memory of what's new. |
| `GAME_CODES` | no | Default `true`. The same for Genshin, HSR, ZZZ, HI3, Wuthering Waves and Endfield. |
| `PING_ROLE_ID` | no | Role to ping in the `DISCORD_CHANNEL_ID` channel. Servers set their own with `/config ping`. |
| `STATE_PATH` | no | Default `state.json` |
| `RUST_LOG` | no | Default `info` |

## `/servant <name>`

Type `/servant` and start typing: autocomplete lists matching servants and all their variants (`ibu` → both Ibuki-Douji, `ibuki saber` narrows it; the Japanese name works too). The reply has the portrait, each skill and the NP, with their icons, cooldowns, NP card and rank. Works in servers and in DMs with the bot.

Text source: official English from the NA server when the servant exists there. For JP-only servants the English is **generated for free from the game's structured effect data** (buff names, targets, turns, values for Lv1 → max). No paid APIs involved. Wording is approximate. Data and images come from [Atlas Academy](https://atlasacademy.io).

## `/materials <name>`
The materials and QP an **FGO** servant needs. By default it covers ascension 0 → 4 and all three skills 1 → 10. Narrow it with `ascension_from`, `ascension_to`, `skill_from` and `skill_to`, and add up to five append skills (over the same skill levels) with `append_skills`. The reply shows the total and each part. Costume unlocks are not counted. Data comes from Atlas Academy (NA, or JP for servants NA doesn't have yet).

## `/nikke <name>`

Same idea for NIKKE: start typing and autocomplete lists matches and their variants (`anis` → Anis, Anis: Sparkling Summer, Anis: Star; `anis summer` narrows it; Japanese/Korean names work too). The reply has the full illustration, class / burst / rarity / element / corporation / weapon, and Skill 1, Skill 2 and Burst with icons and cooldown. The text is the game's official English, with values at max skill level.

Data comes from the community-run [nikke-api](https://nikke-api.pages.dev), which mirrors BlablaLink's public data (unofficial, free, non-commercial; game content © SHIFT UP / Level Infinite). If it ever goes down, only `/nikke` is affected. Point `NIKKE_API_URL` at a mirror or your own deployment to switch.

## `/student <name>`

Same idea for **Blue Archive**: start typing and autocomplete lists matching students and their variants (`hina` → Hina, Hina (Swimsuit), Hina (Dress); `hina swim` or `shina` narrows it; family names, nicknames and Japanese names work too). The reply has the portrait, squad / role / rarity / position, attack & defense types, school & club, weapon, terrain mood, and EX / Basic / Enhanced / Sub skills (including Bond Gear T2 and Unique Weapon ★★ upgrades) with icons and EX cost, shown at max skill level.

Data and images come from [SchaleDB](https://schaledb.com) (unofficial, free, non-commercial; game content © NEXON Games / Yostar). If it ever goes down, only `/student` is affected. Point `SCHALEDB_URL` at a mirror to switch.

## `/agent <name>`

Same idea for **Zenless Zone Zero**: start typing and autocomplete lists matching agents and their variants (`anby` → Anby, Soldier 0 - Anby; `miyabi`, `星見`, specialties and elements work too). The reply has the portrait, rank / specialty / attribute / attack type / faction, and Core Skill (max level F, including Awakened Potential when available), Basic Attack, Dodge, Special Attack, Chain Attack & Ultimate, and Assist with their icons.

Data and images come from [nanoka.cc](https://zzz.nanoka.cc) (unofficial, free, non-commercial; game content © HoYoverse / COGNOSPHERE). If it ever goes down, only `/agent` is affected. Point `ZZZ_API_URL` at a mirror to switch.

## `/bd2 <name>`

Same idea for **Brown Dust 2**: start typing a character or costume name (`justia`, `b-rank idol`, `venaka`, `eclipse`…) and autocomplete lists matching characters. The reply shows the character's portrait, element, damage type, target type (`Very Front` / `Vault`), knockback direction, exclusive gear, field ability, and every costume's skill at `+5` with Potential (plus Burst when available) along with a visual **AoE tile grid** showing the main target (`🎯`), base hit area, Potential range upgrades (`⬜`) and Burst range upgrades (`🟧`).

Data and images come from [DotGG](https://dotgg.gg/brown-dust-2/characters/) / [Brown Dust 2 Wiki](https://browndust2.miraheze.org) (unofficial, free, non-commercial; game content © NEOWIZ / GAMFS N). If it ever goes down, only `/bd2` is affected. Point `BD2_API_URL` at a mirror to switch.

## `/genshin <name>`

Same idea for **Genshin Impact**: start typing (`furina`, `raiden`, `フリーナ`, `traveler pyro`…) and autocomplete lists matching characters. The reply shows the splash art, element, weapon, rarity, title/affiliation/constellation, Normal Attack, Elemental Skill, Elemental Burst (with CD & Energy Cost) and Passive Talents.

Data and images come from [nanoka.cc](https://gi.nanoka.cc) (unofficial, free, non-commercial; game content © HoYoverse / COGNOSPHERE). Point `GENSHIN_API_URL` at a mirror to switch.

## `/hi3 <name>`

Search **Honkai Impact 3rd** by battlesuit or character name. Try `Herrscher of Time` or `Kiana Kaslana`. The reply shows the battlesuit's rank, type, damage, weapon class, Astral Ring when applicable, and a skill preview.

The bot loads the catalog from the [Honkai Impact 3 Wiki](https://honkaiimpact3.fandom.com/wiki/Battlesuits). Set `HI3_API_URL` to use a compatible MediaWiki mirror.

## `/hsr <name>`

Same idea for **Honkai: Star Rail**: start typing (`acheron`, `firefly`, `stelle ice`, `aglaea`, `黄泉`…) and autocomplete lists matching characters. The reply shows the splash art, Path, Combat Type, rarity, faction, Max Energy, Basic ATK (Lv.6), Skill / Ultimate / Talent (Lv.10), Technique, Memosprite skills (for Remembrance) and Bonus Abilities (A2/A4/A6 Traces) with icons.

Data and images come from [nanoka.cc](https://hsr.nanoka.cc) (unofficial, free, non-commercial; game content © HoYoverse / COGNOSPHERE). Point `HSR_API_URL` at a mirror to switch.

## `/resonator <name>`

Same idea for **Wuthering Waves**: `/resonator` searches Resonators (`changli`, `jinhsi`, `rover havoc`, `散華`…) and shows their portrait, Attribute, Weapon, rarity, title/region, Normal Attack, Resonance Skill, Forte Circuit, Resonance Liberation, Intro/Outro Skills and Inherent Skills.

Data and images come from [nanoka.cc](https://ww.nanoka.cc) (unofficial, free, non-commercial; game content © Kuro Games). Point `WUWA_API_URL` at a mirror to switch.

## `/arknights <name>`

Same idea for **Arknights**: start typing (`silverash`, `wisadel`, `surtr`, `amiya`…) and autocomplete lists matching Operators. The reply shows the E2/E1 portrait, rarity, class/branch, position, E2 max stats (HP/ATK/DEF/RES/DP/Block), Trait, Talents, and Skills at M3 with SP costs, recovery/trigger types and skill icons.

Data comes from [ArknightsGamedata](https://github.com/ArknightsAssets/ArknightsGamedata) and images from [ArknightsGameResource](https://github.com/yuanyan3060/ArknightsGameResource) (unofficial, free, non-commercial; game content © Hypergryph / Yostar).

## `/endfield <name>`

Same idea for **Arknights: Endfield**: start typing (`laevatain`, `endministrator`, `perlica`, `gilberta`…) and autocomplete lists matching Operators. The reply shows the portrait, rarity, class, element, weapon type, faction, Lv.90 stats, Basic Attack, Battle Skill, Combo Skill, Ultimate and Talents.

Data and images come from [Endfield.gg / DotGG](https://endfield.gg) (unofficial, free, non-commercial; game content © Hypergryph / GRYPHLINE). Point `ENDFIELD_API_URL` at a mirror to switch.

## `/azurlane <name>`

Same idea for **Azur Lane**: start typing (`new jersey`, `agir`, `enterprise`, `ニュージャージー`…) and autocomplete lists matching shipgirls. The reply shows the portrait, rarity, hull type, faction, ship class, Lv.125 stats, weapon slot efficiencies and all skills with official icons.

Data and images come from [AzurAPI](https://github.com/AzurAPI/azurapi-js-setup) / [Koumakan Wiki](https://azurlane.koumakan.jp) (unofficial, free, non-commercial; game content © Manjuu / Yongshi / Yostar). Point `AZURLANE_API_URL` at a mirror to switch.

## `/nte <name>`

Same idea for **Neverness to Everness (NTE)**: start typing (`sakiri`, `nanally`, `shinku`, `早霧`…) and autocomplete lists matching characters. The reply shows the splash art, rarity, attribute, faction, Esper ability, tags, max-level stats, Normal Attack, Skill, Ultimate, QTE and Passives / Life Skill.

Data and images come from [nanoka.cc](https://nte.nanoka.cc) (unofficial, free, non-commercial; game content © Hotta Studio / Perfect World). Point `NTE_API_URL` at a mirror to switch.

## `/detective <name>`

Same idea for **Silver Palace**: start typing (`ashley`, `cinderella`, `hugin`, `red rose`…) and autocomplete lists matching Detectives. The reply shows the portrait, rarity, element, identity, role, level 1 HP/ATK/DEF, birthday, profile and each skill.

Data and images come from [mc-ctrl/SilverPalaceWiki](https://github.com/mc-ctrl/SilverPalaceWiki) (unofficial; game content belongs to its rights holders), reloaded every 24h. Point `SILVER_PALACE_DATA_URL` at a mirror to switch.

## `/limbus <name>`, `/r1999 <name>`, `/pgr <name>` & `/uma <name>`

- **`/limbus <name>`** — **Limbus Company** Identities (Sinner, 0/00/000 rarity, stats, Slash/Pierce/Blunt resistances, Skill 1–3 & Defense with Sin/Base/Coin power, Combat & Support Passives; data from `limbuscompany.wiki.gg`).
- **`/r1999 <name>`** — **Reverse: 1999** Arcanists (rarity, Afflatus, damage type, tags, Insights I–III and Incantations / Ultimate; data from `reverse1999.fandom.com`).
- **`/pgr <name>`** — **Punishing: Gray Raven** Constructs (rank, class, element, faction, signature weapon, specialty & skills; data from `punishing-gray-raven.fandom.com`).
- **`/uma <name>`** — **Umamusume: Pretty Derby** characters (portrait, catchphrase, VA, profile, bio & real-life racehorse record; data from `umamusume.dotgg.gg`).
- **`/gfl2 <name>`** — **Girls' Frontline 2: Exilium** T-Dolls (rarity, class, weapon type, elements/weaknesses, stats, signature weapon & full skills; data from `gfl2.help`).
- **`/e7 <name>`** — **Epic Seven** Heroes (rarity, element, class, zodiac, Lv.60 awakened stats, S1–S3 skills & Soulburn; data from Fribbels & `epic7db.com`).
- **`/gbf <name>`** — **Granblue Fantasy** Characters (rarity, element, race, weapon specialties, max stats, Charge Attack, Active & Support skills with official art; data from `granblue.team`).

## `/morimens <name>`

A Morimens Awakener's rarity, Realm, role, base stats, Exalt, Command Cards, Enlightens and talents, from the community [Morimens Wiki](https://morimens.fandom.com). Skill ranges run from Lv.1 to max. Some wiki pages are still stubs; the reply says so when there are no skill details.

## `/search <name>`

Searches **every** character and weapon list at once: FGO servants, NIKKE, Blue Archive, ZZZ agents, Brown Dust 2, Genshin, HI3, HSR, WuWa, Arknights, Endfield, Azur Lane, NTE, Silver Palace, Limbus, Path to Nowhere, Reverse: 1999, PGR, Umamusume, GFL2, Epic Seven, GBF, Morimens, and every `/weapon` list. Start typing and the dropdown shows the game next to each match (round-robin, so one big list can't crowd out the others). Picking a result opens the same reply as its game's command. Typing a name and sending without picking uses the top suggestion. GBF is searched from its cached list here, so it does not call the live GBF API on every keystroke.

## `/weapon <wuwa|genshin|hi3|hsr|zzz|endfield|azurlane|nte|limbus|r1999|pgr|uma|gfl2|e7|gbf|morimens> <name>`

Weapon, Light Cone, W-Engine, Arc, E.G.O, Psychube, Artifact, Support Card and Equipment lookup separated by game (all with autocomplete, max-level stats, passives and icons):
- `/weapon wuwa <name>` — Wuthering Waves weapons (Lv.90 stats, R1 → R5)
- `/weapon genshin <name>` — Genshin Impact weapons (Lv.90 stats, R1 & R5)
- `/weapon hi3 <name>` — Honkai Impact 3rd weapons and PRI-ARMs with rarity, ATK, CRT, and effects
- `/weapon hsr <name>` — Honkai: Star Rail Light Cones (Lv.80 HP/ATK/DEF, S1 → S5)
- `/weapon zzz <name>` — Zenless Zone Zero W-Engines (Lv.60 stats, U1 & U5)
- `/weapon endfield <name>` — Arknights: Endfield weapons (Lv.90 ATK, weapon skills Lv.1 → Lv.9)
- `/weapon azurlane <name>` — Azur Lane equipment / gear (max tier stats, damage/RoF & icon)
- `/weapon nte <name>` — Neverness to Everness Arcs (Lv.80 stats, effect Lv.1 → Lv.5 & icon)
- `/weapon limbus <name>` — Limbus Company E.G.O (Risk level, Sin costs, Awakening & Corrosion skills, passive)
- `/weapon r1999 <name>` — Reverse: 1999 Psychubes (Lv.60 stats, special stat, Amplification Lv.1 & Lv.5)
- `/weapon pgr <name>` — Punishing: Gray Raven 6★ Weapons (ATK/CRIT, passive & lore)
- `/weapon uma <name>` — Umamusume Support Cards (SSR/SR/R, type, event skills & hint skills)
- `/weapon gfl2 <name>` — Girls' Frontline 2 Weapons (ATK, substat, trait & Calib. 1 → 6 effect)
- `/weapon e7 <name>` — Epic Seven Artifacts (class restriction, max Lv.30 stats & max-level effect)
- `/weapon gbf <name>` — Granblue Fantasy Weapons (element, weapon type, max stats & weapon skills)
- `/weapon morimens <name>` — Morimens Wheels of Destiny (rarity, Realm, attribute, Awakener and effect)

## `/revenue [game]`

Monthly mobile gacha revenue from the public table at [eog.gg/revenue](https://eog.gg/revenue/) (mobile estimates, rounded, third-party, not official).

- `/revenue` with no game: the top 20 for the latest month, with change from the month before.
- `/revenue <game>`: that game's rank, publisher, latest revenue, change, previous month, peak and up to 17 months of history. Start typing for suggestions, or part of a name works too.

The table is fetched every 6 hours, so the numbers can lag the site by up to that long.

## `/patch-notes <game>`

Shows the latest official patch / update announcement for a game, plus links to other recent notices. It uses open, keyless feeds:

| Source | Games |
|---|---|
| Steam news API | Morimens, Blue Archive, ZZZ, Wuthering Waves, Endfield, NTE, Limbus, Reverse: 1999, PGR, Umamusume, GFL2, Epic Seven, Granblue Fantasy, Honkai Impact 3rd |
| HoYoLAB official news API | Genshin Impact, Honkai: Star Rail |
| Link only (no open feed found) | FGO, NIKKE, Brown Dust 2, Arknights, Azur Lane |

The Steam and HoYoLAB posts are quoted from the official announcement, truncated, with a link to the full text. To add a game, add a row to `GAMES` in `src/patchnotes.rs`. Discord allows at most 25 choices. Run `cargo test live_every_game -- --ignored --nocapture` to check every feed.

## `/banner <game>`

Lists the gacha banners running right now and the day each one ends (with the days left). Games: Genshin Impact, Honkai: Star Rail, Wuthering Waves, Limbus Company, Arknights: Endfield, Blue Archive, Azur Lane, FGO JP (Atlas Academy), NIKKE (Global dates from [Prydwen](https://www.prydwen.gg/nikke/banners)) and Morimens (official Steam announcements, including today's pair in a daily rotation).

The data comes from each game's community wiki, read through the wiki's own API (no key needed). Each game reads one banner list page: Genshin `Wish/List` and HSR `Warp/List` on Fandom, WuWa `Convene/List` on Fandom, Limbus `Extraction/Banner History` and Endfield `Headhunting/Banners` on wiki.gg, and Blue Archive's Global `Banner List`. Azur Lane has no single banner list, so the bot reads the EN news cards on the wiki main page, follows each event page and keeps the dated limited-construction picks (plus the active Capsule Rerun choices). The bot fetches the page when you run the command, so there is no cache. Dates are the ones the wiki lists. Reset hours may differ, so the footer says to check in game.

Not offered: Zenless Zone Zero, Honkai Impact 3rd, NIKKE, Arknights, FGO and the other games. I checked their wikis, and none has a dated list of current banners that the bot can read.

## `/pity` — pull counter

Track pulls toward pity in Genshin Impact, Honkai: Star Rail and Zenless Zone Zero. Entry is manual, and replies are private. The character (Agent), weapon (Light Cone, W-Engine) and standard banners each have their own counter.

- **`/pity set <game> <banner> <pulls> [guaranteed]`** — start a counter from your in-game history, or fix a mistake.
- **`/pity add <game> <banner> <pulls>`** — log pulls that gave no 5★ / S-Rank.
- **`/pity five-star <game> <banner> [featured] [pulls_after]`** — log a 5★ / S-Rank. `featured` is needed except on the standard banner. `pulls_after` counts the pulls left over from the same batch.
- **`/pity show`** — every counter, with the pulls left to hard pity and whether the featured one is guaranteed.

Hard pity is 90 pulls on the character and standard banners and 80 on the weapon banner. Soft pity isn't shown, since its starting point is a community estimate. In Genshin's weapon banner, "featured" means your Epitomized Path weapon, and the guarantee ends with the banner. Other banner types (Chronicled Wish, Bangboo and the like) aren't tracked. Counters are part of your userspace, so `/space export`, `import` and `reset` include them.

## Userspace: `/box`, `/comp`, `/space`

Each user keeps their own box of characters and their comps (teams) per game. Entry is manual, and the data is saved in `userspace.json`, next to `state.json`, keyed by Discord user id.

Games: Genshin Impact, Honkai: Star Rail, Zenless Zone Zero, Honkai Impact 3rd, NIKKE, Fate/Grand Order and Morimens.

- **`/box add|remove|show <game>`** — manage the characters you own. `add` takes several names separated by commas and tells you which were added, which were already there and which were refused. It suggests names from the game's list as you type (Genshin, HSR, ZZZ, HI3, NIKKE, FGO and Morimens) and `remove` suggests from your own box. A typed name that isn't on the list is still accepted.
- **`/comp-save <game> <name> <units> [note]`** — save a comp of up to 6 units, separated by commas. Unit names are suggested from the game's list as you type each one, and earlier names are kept. Saving a comp with the same name replaces it.
- **`/comp [name] [game] [user]`** — show a comp. Names are suggested from the owner's comps. With no name, it lists the comps saved for that game (or for every game) as a menu: pick one to show it. Longer lists page through 25 at a time with Previous and Next. Each unit name links to its Prydwen page (NIKKE) or its Fandom wiki page (other games). Links are built from the name, so a misspelled name leads to a missing page. It replies publicly, so you can share it in the channel. If the name exists in more than one game, add `game`.
- **`/comp-edit <game> <name> [new_name] [units] [note] [clear_note]`** — change one of your comps. Only the fields you fill in change: `units` replaces all the units, `note` replaces the note, and `clear_note` set to true removes it. Names are suggested from your comps for that game.
- **`/comp-delete <game> <name>`** — delete one of your comps. Names are suggested from your comps for that game.
- **`/space show`** — a summary of your userspace.
- **`/space export`** — a backup file, sent privately to you.
- **`/space import <file>`** — merge a backup into your userspace. Characters and comps you already have are kept, and comps with the same name as an existing one are skipped.
- **`/space reset confirm:true`** — delete your whole userspace.

Use `/space export` regularly. A backup can be restored on any Discord account, so a userspace isn't lost if you leave or lose your account. The userspace is per Discord account, and nothing is read from the games themselves, so everything in it is what you typed or imported. Limits: 1000 characters per game, 50 comps per game, and 6 units per comp.

## `/status`

Shows how the bot's background data sources are doing. For each source it gives the time of the last successful fetch, and, if the last checks failed, how many times in a row and the last error. A source with three or more failures in a row turns the embed red.

It covers the App Store and Atlas checks, redeem codes, HoYoLAB notices, event feeds, the Atlas servant list and the `/banner` wiki lists. The registry is kept in memory, so it starts empty after a restart and fills in as each source is next checked. Nothing is saved to disk.

## `/tier-list <game>`

Shows a summary card with a clickable link, mode/tier overview table, extra resources and banner image pointing to the most reputable community tier list for all 20 supported games (Morimens, FGO, NIKKE, Blue Archive, ZZZ, Brown Dust 2, Genshin Impact, HSR, Wuthering Waves, Arknights, Arknights: Endfield, Azur Lane, Neverness to Everness, Limbus Company, Reverse: 1999, Punishing: Gray Raven, Umamusume, Girls' Frontline 2, Epic Seven, Granblue Fantasy).

## Requirements

Rust **1.88+** (a recent stable). Install or update with [rustup](https://rustup.rs):

```bash
rustup update stable
```

`rust-toolchain.toml` makes rustup pick stable automatically inside this repo.

## Run

```bash
cargo run --release
```

### 24/7 options

**Pre-built binaries (any machine)**: every push builds all of these in GitHub Actions (download from the run's *Artifacts*; tag `vX.Y.Z` to get them as a GitHub Release):

| Platform | Artifact |
|---|---|
| Linux x86-64 (PC, VPS, Oracle x86 VM) | `chaldea-helper-linux-x86_64` |
| Linux ARM64 (Pi 3/4/5 on 64-bit OS, Oracle free ARM VM) | `chaldea-helper-linux-aarch64` |
| Linux ARMv7 (32-bit Pi OS) | `chaldea-helper-linux-armv7` |
| Windows x86-64 | `chaldea-helper-windows-x86_64` |
| macOS Apple Silicon | `chaldea-helper-macos-aarch64` |

Linux builds need glibc 2.34+ (Debian 12 / Pi OS Bookworm / Ubuntu 22.04 or newer). Not sure which Pi build you need? `uname -m`: `aarch64` → aarch64, `armv7l` → armv7.

**Build it yourself / low-disk devices**: don't build on a small SD card. Cross-compile elsewhere and copy the ~5 MB binary:
```bash
rustup target add aarch64-unknown-linux-gnu        # or armv7-unknown-linux-gnueabihf
sudo apt install gcc-aarch64-linux-gnu             # or gcc-arm-linux-gnueabihf
CC_aarch64_unknown_linux_gnu=aarch64-linux-gnu-gcc cargo build --release --features vendored-openssl --target aarch64-unknown-linux-gnu
```
(linkers are already configured in `.cargo/config.toml`)

On Linux the bot needs OpenSSL. A native build uses the system copy, so install its headers first (`sudo apt install pkg-config libssl-dev`). `--features vendored-openssl` compiles it into the binary instead (needs `perl` and `make`), which is what cross-builds and the pre-built binaries do. A vendored binary only gets OpenSSL fixes when it is rebuilt.

**Docker**
```bash
docker build -t chaldea-helper .   # builds for whatever CPU you're on
docker run -d --name chaldea-helper --restart unless-stopped --env-file .env -v chaldea-data:/data chaldea-helper
```
- The image runs as a non-root user. All state (`state.json`, `guilds.json`, `codes.json`, event and notice caches) is in `/data`, so keep the `-v` volume to keep per-server settings across restarts and upgrades.
- `.env` is not copied into the image (see `.dockerignore`). Pass secrets with `--env-file` or `-e`.
- To upgrade: `docker build -t chaldea-helper . && docker rm -f chaldea-helper`, then run the `docker run` command again. The volume is reused.
Multi-arch image (x86-64 + ARM64 + ARMv7) in one go:
```bash
docker buildx build --platform linux/amd64,linux/arm64,linux/arm/v7 -t chaldea-helper .
```

**Nix / NixOS** (flakes must be enabled)
```bash
nix develop                  # shell with cargo, rustc, clippy, rustfmt, rust-analyzer
nix build                    # ./result/bin/chaldea-helper (runs the offline tests)
nix build .#aarch64          # cross-build for 64-bit Pi OS (.#armv7 for 32-bit)
```
With [direnv](https://direnv.net), `direnv allow` loads the dev shell when you enter the repo. The cross-built binaries link against the Nix store, so copy them with `nix copy` to a machine that has Nix. For Pi OS, use the pre-built binaries above.

To run it as a NixOS service, add this repo as a flake input and import the module:
```nix
imports = [ inputs.chaldea-helper.nixosModules.default ];
services.chaldea-helper = {
  enable = true;
  environmentFile = "/etc/chaldea-helper.env";  # DISCORD_TOKEN=..., chmod 600
  settings.CHECK_INTERVAL_HOURS = "1";          # optional, non-secret only
};
```

**systemd**: see `chaldea-helper.service` (keeps env vars in `/etc/chaldea-helper.env`, outside the repo).

## Roadmap

- `/servant` extras: class/append passives, per-level effect values, ascension/costume art picker.
- Diff the master data between versions to announce *what* changed (new servants, banners, events).
- Checksum/size tracking of the APK as a fallback if the page has no version text.
- Per-user `/reminders` opt-in (subscribe yourself from Discord instead of via env vars).
- More games (the update sources and reset times are pluggable).
- Per-source toggles and multiple channels.

## `/ptn <name>`

Search Path to Nowhere Sinners by name. The response includes available level 90 stats and level 1 skills from the [Path to Nowhere Wiki](https://pathtonowhere.wiki.gg/). The roster refreshes every 12 hours; the wiki is an unofficial community source.
