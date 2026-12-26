FROM --platform=$BUILDPLATFORM node:24.24.0-alpine AS web
WORKDIR /src
COPY projects/baton/web/package.json projects/baton/web/package-lock.json ./projects/baton/web/
RUN npm --prefix projects/baton/web ci --no-audit --no-fund
COPY projects/baton/web ./projects/baton/web
RUN node projects/baton/web/scripts/build.mjs

FROM --platform=$BUILDPLATFORM rust:1.100.1-slim-bookworm AS builder
ARG TARGETARCH
ARG BATON_VERSION
ENV BATON_VERSION=${BATON_VERSION}
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates gcc-aarch64-linux-gnu \
 && rm -rf /var/lib/apt/lists/*
ENV CC_aarch64_unknown_linux_gnu=aarch64-linux-gnu-gcc
WORKDIR /src
COPY projects/baton/Cargo.toml projects/baton/Cargo.lock projects/baton/build.rs ./projects/baton/
COPY projects/baton/rules ./projects/baton/rules
COPY projects/baton/src ./projects/baton/src
COPY projects/baton/web/design ./projects/baton/web/design
COPY projects/baton/web/src ./projects/baton/web/src
COPY projects/baton/web/scripts ./projects/baton/web/scripts
COPY projects/baton/web/tsconfig.json projects/baton/web/package.json ./projects/baton/web/
COPY --from=web /src/projects/baton/web/dist ./projects/baton/web/dist
ENV BATON_SKIP_WEB_BUILD=1
WORKDIR /src/projects/baton
RUN if [ "$TARGETARCH" = "arm64" ]; then \
      rustup target add aarch64-unknown-linux-gnu && \
      CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc cargo build --release --locked --target aarch64-unknown-linux-gnu && \
      mkdir -p /out && cp target/aarch64-unknown-linux-gnu/release/baton /out/baton; \
    else \
      cargo build --release --locked && \
      mkdir -p /out && cp target/release/baton /out/baton; \
    fi
RUN mkdir -p /out/data

FROM --platform=$TARGETPLATFORM debian:bookworm-slim AS runtime
ENV BATON_HOST=0.0.0.0 \
    BATON_PORT=8787 \
    BATON_DATA_DIR=/data \
    BATON_LOG=info \
    BATON_DELIVERY=docker \
    SSL_CERT_FILE=/etc/ssl/certs/ca-certificates.crt
COPY --from=builder /etc/ssl/certs /etc/ssl/certs
COPY --from=builder /usr/share/ca-certificates /usr/share/ca-certificates
COPY --from=builder /out/baton /usr/local/bin/baton
COPY --from=builder --chown=65534:65534 /out/data /data
COPY LICENSE /usr/share/doc/baton/LICENSE
COPY projects/baton/README.md /usr/share/doc/baton/README.md
COPY projects/baton/THIRD_PARTY_NOTICES.md /usr/share/doc/baton/THIRD_PARTY_NOTICES.md
COPY projects/baton/config.example.json /usr/share/doc/baton/config.example.json
USER 65534:65534
EXPOSE 8787
VOLUME ["/data"]
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 CMD ["/usr/local/bin/baton", "healthcheck"]
ENTRYPOINT ["/usr/local/bin/baton"]
