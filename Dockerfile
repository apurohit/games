FROM rust:1-slim-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY public ./public
RUN cargo build --release --locked

FROM debian:bookworm-slim
RUN useradd --uid 1000 --create-home --shell /usr/sbin/nologin bingo \
 && mkdir -p /data && chown bingo:bingo /data
COPY --from=build /src/target/release/bingo /usr/local/bin/bingo
USER bingo
ENV DATA_DIR=/data
EXPOSE 3000
VOLUME ["/data"]
CMD ["bingo"]
