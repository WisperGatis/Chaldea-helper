FROM rust:1-slim AS build
WORKDIR /app
RUN apt-get update \
    && apt-get install -y --no-install-recommends pkg-config libssl-dev \
    && rm -rf /var/lib/apt/lists/*
COPY . .
RUN cargo build --release --locked

FROM debian:stable-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --create-home --home-dir /home/bot --uid 10001 bot \
    && mkdir /data && chown bot:bot /data
COPY --from=build /app/target/release/chaldea-helper /usr/local/bin/chaldea-helper

# All state (state.json, guilds.json, userspace.json, codes.json, events.json, notices.json) lives in /data.
ENV STATE_PATH=/data/state.json
WORKDIR /data
VOLUME ["/data"]
USER bot
CMD ["chaldea-helper"]
