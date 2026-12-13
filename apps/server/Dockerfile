# Librelog server image. Build from the repository root:
# docker build -f apps/server/Dockerfile -t librelog-server .
# The same Dockerfile builds librelog-cloud with --build-arg BIN=librelog-cloud.
#
# Both stages run on Alpine. Search by meaning uses Alpine's own ONNX Runtime
# package, linked dynamically, so the final image stays small.

ARG ALPINE_VERSION=3.23

FROM rust:1.94-alpine${ALPINE_VERSION} AS build
ARG BIN=librelog-server
# Optional limit on parallel compile jobs, for a small machine that also runs
# other apps. Leave it unset to use every core.
ARG BUILD_JOBS
WORKDIR /src
RUN apk add --no-cache build-base clang clang-dev cmake linux-headers onnxruntime-dev openssl-dev perl pkgconf
# musl targets link statically by default; ONNX Runtime is a shared library.
ENV RUSTFLAGS="-C target-feature=-crt-static" \
    ORT_LIB_LOCATION=/usr/lib \
    ORT_PREFER_DYNAMIC_LINK=1
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --locked --release ${BUILD_JOBS:+-j "$BUILD_JOBS"} -p "$BIN" \
 && mkdir -p /out \
 && cp "target/release/$BIN" /out/librelog-server \
 && strip /out/librelog-server

FROM alpine:${ALPINE_VERSION}
RUN apk add --no-cache ca-certificates curl ffmpeg libgcc libssl3 libstdc++ onnxruntime tini \
 && adduser -S -D -H -u 10001 -h /data librelog \
 && mkdir -p /data && chown librelog /data
COPY --from=build /out/librelog-server /usr/local/bin/librelog-server
ENV LIBRELOG_DATA_DIR=/data \
    LIBRELOG_ADDR=0.0.0.0:8787
USER librelog
VOLUME /data
EXPOSE 8787
HEALTHCHECK --interval=30s --timeout=5s CMD curl -fsS http://127.0.0.1:8787/healthz || exit 1
ENTRYPOINT ["/sbin/tini", "--", "librelog-server"]
CMD ["serve"]
