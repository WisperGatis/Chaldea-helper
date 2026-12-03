FROM rust:1-slim AS build
WORKDIR /app
COPY . .
RUN cargo build --release

FROM debian:stable-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
WORKDIR /data
COPY --from=build /app/target/release/chaldea-helper /usr/local/bin/chaldea-helper
ENV STATE_PATH=/data/state.json
CMD ["chaldea-helper"]
