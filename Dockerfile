# syntax=docker/dockerfile:1

FROM rust:1-bookworm AS build
RUN rustup target add wasm32-unknown-unknown \
    && cargo install --locked cargo-leptos
WORKDIR /src
COPY . .
ENV SQLX_OFFLINE=true
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/src/target \
    cargo leptos build --release \
    && mkdir /out \
    && cp target/release/jas /out/ \
    && cp -r target/site /out/

FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates libssl3 \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 jas \
    && install -d -o jas -g jas /var/lib/jas
COPY --from=build /out/jas /usr/local/bin/jas
COPY --from=build /out/site /usr/local/share/jas/site
ENV LEPTOS_OUTPUT_NAME=jas \
    LEPTOS_SITE_ROOT=/usr/local/share/jas/site \
    LEPTOS_SITE_PKG_DIR=pkg \
    LEPTOS_ENV=PROD
USER jas
# Relative defaults (jas.toml, jas.db, ipas/) resolve here.
WORKDIR /var/lib/jas
VOLUME /var/lib/jas
EXPOSE 3000
CMD ["jas"]
