# Built on the machine at hand for either kind of processor, because compiling under emulation takes very long.
FROM --platform=$BUILDPLATFORM ghcr.io/rust-cross/cargo-zigbuild:0.25.1@sha256:e98041d7748fa23021dc2ceabd710cf86548bdec7e934da7cc6c152f15566e69 AS build
ARG TARGETARCH
WORKDIR /app
COPY seven_wonders/ seven_wonders/
COPY web/ web/
COPY rust/ rust/
COPY training/src/ training/src/
# "locked": the builds for both processors take turns, because they unpack the same libraries.
RUN --mount=type=cache,sharing=locked,target=/usr/local/cargo/registry --mount=type=cache,target=/app/rust/target \
    case "$TARGETARCH" in amd64) cpu=x86_64 ;; arm64) cpu=aarch64 ;; *) echo "No build for $TARGETARCH"; exit 1 ;; esac \
    && cargo zigbuild --release --locked --manifest-path rust/Cargo.toml --target "$cpu-unknown-linux-musl" \
    && cp "rust/target/$cpu-unknown-linux-musl/release/seven-wonders" /seven-wonders

FROM alpine:3.23@sha256:469c9ea410b9215eaee7976ba6c0639039b444be8e5d638f7abbada189971eb2
WORKDIR /app
RUN install -d -m 0700 -o 10001 -g 10001 /app/data/family
COPY --from=build /seven-wonders /usr/local/bin/
COPY web/ web/

USER 10001:10001
EXPOSE 4174
STOPSIGNAL SIGINT
HEALTHCHECK --interval=15s --timeout=5s --start-period=5s --retries=3 \
    CMD ["wget", "-q", "-T", "3", "-O", "/dev/null", "http://127.0.0.1:4174/healthz"]
CMD ["seven-wonders", "--lan", "--port", "4174"]
