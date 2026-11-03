FROM rust:1-slim-trixie AS build
WORKDIR /src

# Build dependencies once so source edits only recompile the crate.
COPY Cargo.toml Cargo.lock ./
RUN mkdir -p src \
 && printf 'pub fn placeholder() {}\n' > src/lib.rs \
 && printf 'fn main() {}\n' > src/main.rs \
 && cargo build --release --locked \
 && rm -rf src

COPY src ./src
COPY public ./public
# COPY can preserve older mtimes than the placeholder build; force the real crate.
RUN touch src/lib.rs src/main.rs \
 && cargo build --release --locked

FROM debian:trixie-slim

RUN apt-get update \
 && apt-get install -y --no-install-recommends curl \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --uid 1000 --create-home --shell /usr/sbin/nologin bingo \
 && mkdir -p /data && chown bingo:bingo /data

COPY --from=build /src/target/release/bingo /usr/local/bin/bingo

USER bingo
ENV DATA_DIR=/data \
    PORT=3000 \
    RUST_LOG=info
EXPOSE 3000
VOLUME ["/data"]
STOPSIGNAL SIGTERM
HEALTHCHECK --interval=30s --timeout=3s --start-period=5s --retries=3 \
  CMD curl -fsS "http://127.0.0.1:${PORT}/api/health" || exit 1
CMD ["bingo"]
