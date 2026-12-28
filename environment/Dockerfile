FROM rust:1.85-bookworm

ENV CARGO_NET_OFFLINE=true
WORKDIR /app

COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY tests ./tests
RUN cargo build --release --offline --locked
