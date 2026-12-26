# syntax=docker/dockerfile:1

FROM rust:1-bookworm AS builder
WORKDIR /build

COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN cargo build --release --locked --bin sampati-ce

FROM node:22-bookworm-slim AS runtime
WORKDIR /app

ENV SAMPATI_ENV=production \
    SAMPATI_BIND_ADDR=0.0.0.0:8000 \
    SAMPATI_DATABASE_PATH=/app/data/sampati.db \
    SAMPATI_STORAGE_DIR=/app/data/evidence_blobs \
    SAMPATI_PLUGINS_DIR=/app/plugins

RUN groupadd -r -g 1001 sampati \
    && useradd -r -u 1001 -g sampati -d /app -s /usr/sbin/nologin sampati \
    && mkdir -p /app/data/evidence_blobs /app/plugins /app/evals \
    && chown -R sampati:sampati /app

COPY --from=builder /build/target/release/sampati-ce /usr/local/bin/sampati-ce
COPY --chown=sampati:sampati evals ./evals

USER sampati
EXPOSE 8000

HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
  CMD node -e "fetch('http://127.0.0.1:8000/healthz').then(r => process.exit(r.ok ? 0 : 1)).catch(() => process.exit(1))"

CMD ["sampati-ce", "serve"]
