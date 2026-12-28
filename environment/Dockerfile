FROM rust:1.85-bookworm

ENV CARGO_NET_OFFLINE=true
WORKDIR /app

# rustfmt and clippy are not part of the default rustup profile in the official image.
RUN rustup component add rustfmt clippy

COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY tests ./tests
RUN cargo build --release --offline --locked
