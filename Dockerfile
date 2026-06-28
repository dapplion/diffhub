# syntax=docker/dockerfile:1

# ---- stage 1: build the SPA ----
FROM node:22-bookworm-slim AS frontend
WORKDIR /frontend
COPY frontend/package.json frontend/package-lock.json ./
RUN npm ci
COPY frontend/ ./
RUN npm run build

# ---- stage 2: build the Rust backend ----
FROM rust:1-bookworm AS backend
WORKDIR /app
# Cache dependency builds: compile deps against a stub, then the real sources.
COPY backend/Cargo.toml backend/Cargo.lock ./
RUN mkdir src && echo "fn main() {}" > src/main.rs && cargo build --release && rm -rf src
COPY backend/src ./src
RUN touch src/main.rs && cargo build --release

# ---- stage 3: runtime ----
FROM debian:bookworm-slim AS runtime
# gh CLI + CA certificates (gh needs system roots for TLS to GitHub).
RUN apt-get update \
    && apt-get install -y --no-install-recommends curl ca-certificates \
    && curl -fsSL https://cli.github.com/packages/githubcli-archive-keyring.gpg \
        -o /usr/share/keyrings/githubcli-archive-keyring.gpg \
    && chmod go+r /usr/share/keyrings/githubcli-archive-keyring.gpg \
    && echo "deb [arch=$(dpkg --print-architecture) signed-by=/usr/share/keyrings/githubcli-archive-keyring.gpg] https://cli.github.com/packages stable main" \
        > /etc/apt/sources.list.d/github-cli.list \
    && apt-get update \
    && apt-get install -y --no-install-recommends gh \
    && apt-get purge -y curl \
    && rm -rf /var/lib/apt/lists/*

# Run as a non-root user; /data is a writable volume for the viewed-state DB.
RUN useradd --system --create-home --uid 10001 diffhub \
    && mkdir -p /data && chown diffhub /data

WORKDIR /app
COPY --from=backend /app/target/release/backend /usr/local/bin/diffhub
COPY --from=frontend /frontend/dist /app/static

USER diffhub
ENV STATIC_DIR=/app/static \
    DIFFHUB_DB=/data/viewed.db \
    BIND=0.0.0.0:8787
EXPOSE 8787
VOLUME ["/data"]
CMD ["diffhub"]
