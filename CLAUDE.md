# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Commands

```bash
cargo build --release                 # binary: target/release/chaldea-helper
cargo run --release                   # needs only DISCORD_TOKEN; reads ./.env if present
cargo test                            # offline unit tests
cargo test next_reset_is_strictly_after_and_on_time   # single test, by name substring
cargo test -- --ignored --nocapture   # network tests (live Atlas Academy / iTunes), run on demand
```

No clippy/rustfmt step is configured in CI. CI (`.github/workflows/build.yml`) runs `cargo audit` and `cargo test --locked` and builds five targets on every push; tags `v*` also publish a GitHub Release, once the tests and builds pass.

Cross-compiling for the Pi targets needs the GNU cross linkers, which are already set in `.cargo/config.toml`. Targets are `aarch64-unknown-linux-gnu` and `armv7-unknown-linux-gnueabihf`.

## Architecture

The crate is a single binary, a Discord bot with no library target. `src/main.rs` starts three independent tasks:

1. **`poll_loop`** (`main.rs`) runs on a fixed interval (`CHECK_INTERVAL_HOURS`). Each tick it fetches every enabled source (`sources.rs`: iTunes lookup for FGO JP, Atlas `/info`, iTunes lookup for NIKKE). Each result is an `Observation` with a `source` string. The loop compares each observation's version with `state.json` (`state.rs`, a `HashMap<source, version>`).
   - First sighting of a source records a baseline and sends nothing.
   - A changed version sends an embed. If sending fails, the state is not saved, so the next tick retries.
   - A source's `source` string is its state key. Renaming it resets its baseline and causes a silent re-baseline, so don't rename it casually.
2. **`reset::run`** sleeps until the earliest upcoming daily-reset or warning event across the configured games, sends it, and repeats. Times are UTC seconds-of-day from `config.rs`, with a unit test covering the next-time arithmetic.
3. **Gateway (`commands.rs`)** runs only when `ENABLE_COMMANDS` is true. It registers the `/servant` slash command with autocomplete and uses empty gateway intents, since it only needs interaction events.

Shared pieces:
- `config.rs` is the only place env vars are read. It includes a small `.env` parser where real environment variables win. It requires only `DISCORD_TOKEN`. `DISCORD_CHANNEL_ID` and `DISCORD_DM_USER_IDS` are optional operator extras.
- `notify.rs` (`Dest`) delivers an embed to the env channel, the env DM recipients, and every server channel in `guilds.rs` that follows the game. `send(game, embed)` returns `Err` only when nothing was delivered, which is what triggers the retry above (a server channel Discord refuses, e.g. 403, doesn't count). Otherwise destinations that failed with a network error, 429 or 5xx are retried alone, in memory. Use `send_once` if the caller won't send again.
- `codes.rs` polls the NIKKE redeem-code feed (`nikke-api.pages.dev/api/codes`) every interval, announces newly active codes, and remembers them in `codes.json`. `/redeem-code` reads the same memory.
- `guilds.rs` holds per-server `/config` settings (alert channel, ping role, tracked games) in `guilds.json` next to `state.json`. `guild_delete` and `ready` prune servers the bot left.

`/servant` data flow (`commands.rs`, `atlas.rs`, `describe.rs`):
- A background task (`refresh_servants` in `main.rs`) loads the Atlas servant list into memory every 24h, retrying every 10 minutes on failure. Autocomplete and name lookup search that in-memory list (`atlas::search`).
- For a chosen servant, the bot fetches the NA `/nice` data first, which has official English. If NA returns 404, it falls back to JP. JP text is Japanese, so `describe.rs` generates English from the structured `functions` data.
- Discord limits apply: at most 10 embeds per reply, and descriptions are truncated.

## Conventions and gotchas

- The Rust toolchain must be at least 1.88 (`rust-version` in `Cargo.toml`). `rust-toolchain.toml` selects stable.
- The `target/` directory in the working tree is build output. It's git-ignored, and so are `.env` and `state.json`.
- Docker (`Dockerfile`) keeps state at `/data/state.json`, using `STATE_PATH`. The systemd unit reads env from `/etc/chaldea-helper.env`.
- Keep reset defaults in `config.rs` and document changes in `.env.example` and the README. The README's reset table is user-facing.
