# SLIM-RPC Gateway Dockerfile
# Multi-stage build using Debian for better compatibility

# Stage 1: Build
FROM rust:1.85-slim-bookworm AS builder

RUN apt-get update && apt-get install -y pkg-config libssl-dev && rm -rf /var/lib/apt/lists/*

WORKDIR /app

# Copy manifests
COPY Cargo.toml ./

# Create dummy main to cache dependencies
RUN mkdir -p src && \
    echo "fn main() {}" > src/main.rs && \
    cargo build --release && \
    rm -rf src

# Copy actual source
COPY src ./src

# Build release binary
RUN cargo build --release

# Stage 2: Runtime
FROM debian:bookworm-slim

RUN apt-get update && apt-get install -y ca-certificates libssl3 && rm -rf /var/lib/apt/lists/*

WORKDIR /app

# Copy binary from builder
COPY --from=builder /app/target/release/slim-gateway /app/slim-gateway

# Non-root user
RUN groupadd -r gateway && useradd -r -g gateway gateway
USER gateway

# Environment defaults
ENV PORT=3100
ENV TARGET_RPC_URL=https://eth.llamarpc.com
ENV CACHE_TTL_SECS=12
ENV RUST_LOG=slim_gateway=info

EXPOSE 3100

CMD ["/app/slim-gateway"]
