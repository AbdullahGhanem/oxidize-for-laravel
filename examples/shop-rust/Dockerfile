FROM rust:1.99-bookworm AS build
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY crates crates
COPY examples/shop-rust examples/shop-rust
RUN cargo build --locked --release -p shop-rust

FROM debian:bookworm-slim
WORKDIR /app
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /app/target/release/shop-rust /usr/local/bin/shop-rust
COPY examples/shop-rust/resources/views resources/views
USER 65534:65534
CMD ["shop-rust", "serve"]
