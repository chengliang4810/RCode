# syntax=docker/dockerfile:1

# Native-arch static builder (supports linux/amd64 and linux/arm64 runners).
FROM rust:1-alpine AS builder

ARG TARGETARCH

RUN apk add --no-cache build-base musl-dev pkgconfig perl make

WORKDIR /build

# Copy Rust workspace manifests and sources only to keep build cache tight.
COPY Cargo.toml Cargo.loc[k] ./
COPY crates ./crates

# Build fully static musl binaries for both gcode-relay and gcode-push-relay.
# Explicit --target ensures target RUSTFLAGS do not affect host proc-macros,
# while bundling SQLite (rusqlite bundled) statically into the final executable.
# Cache mounts preserve Cargo registry, git checkouts, and compiled dependency
# artifacts across version bumps.
RUN --mount=type=cache,id=gcode-relay-native-cargo-registry-${TARGETARCH},target=/usr/local/cargo/registry/cache \
    --mount=type=cache,id=gcode-relay-native-cargo-git-${TARGETARCH},target=/usr/local/cargo/git/db \
    --mount=type=cache,id=gcode-relay-native-target-${TARGETARCH},target=/build/target \
    set -eu; \
    HOST_TRIPLE="$(rustc -vV | sed -n 's/^host: //p')"; \
    export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS="-C target-feature=+crt-static"; \
    export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_RUSTFLAGS="-C target-feature=+crt-static"; \
    cargo build --release --manifest-path Cargo.toml -p gcode-relay-server --target "${HOST_TRIPLE}" --bins; \
    mkdir -p /out/bin /out/data; \
    cp "target/${HOST_TRIPLE}/release/gcode-relay" /out/bin/gcode-relay; \
    cp "target/${HOST_TRIPLE}/release/gcode-push-relay" /out/bin/gcode-push-relay; \
    chmod 0755 /out/bin/gcode-relay /out/bin/gcode-push-relay; \
    touch /out/data/.keep; \
    chown -R 65532:65532 /out/data

FROM gcr.io/distroless/static-debian12:nonroot AS runtime

COPY --from=builder /out/bin/gcode-relay /usr/local/bin/gcode-relay
COPY --from=builder /out/bin/gcode-push-relay /usr/local/bin/gcode-push-relay
COPY --from=builder --chown=65532:65532 /out/data /data

USER nonroot:nonroot

ENV GCODE_RELAY_SERVER_HOST=0.0.0.0 \
    GCODE_RELAY_SERVER_PORT=8787 \
    GCODE_PUSH_RELAY_DATABASE_PATH=/data/push-relay.sqlite

EXPOSE 8787 8788

HEALTHCHECK --interval=30s --timeout=5s --start-period=5s --retries=3 \
  CMD ["/usr/local/bin/gcode-relay", "--healthcheck"]

ENTRYPOINT ["/usr/local/bin/gcode-relay"]
