# Librelog server image. Build from the repository root:
# docker build -f apps/server/Dockerfile -t librelog-server .
# The same Dockerfile builds librelog-cloud with --build-arg BIN=librelog-cloud.

FROM rust:1.94-bookworm AS build
ARG BIN=librelog-server
# Parallel compile jobs. Set a low number (e.g. 2) on a small VPS that also
# runs other apps, so the build does not run it out of memory.
ARG BUILD_JOBS=
WORKDIR /src
RUN apt-get update \
 && apt-get install -y --no-install-recommends cmake clang pkg-config \
 && rm -rf /var/lib/apt/lists/*
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --locked --release ${BUILD_JOBS:+-j "$BUILD_JOBS"} -p "$BIN" \
 && mkdir -p /out \
 && cp "target/release/$BIN" /out/server \
 && (cp target/release/libonnxruntime*.so* /out/ 2>/dev/null || true)

FROM debian:bookworm-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates ffmpeg tini curl \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --home /data librelog \
 && mkdir -p /data && chown librelog /data
COPY --from=build /out/ /usr/local/lib/librelog/
RUN ln -s /usr/local/lib/librelog/server /usr/local/bin/librelog-server
ENV LD_LIBRARY_PATH=/usr/local/lib/librelog \
    LIBRELOG_DATA_DIR=/data \
    LIBRELOG_ADDR=0.0.0.0:8787
USER librelog
VOLUME /data
EXPOSE 8787
HEALTHCHECK --interval=30s --timeout=5s CMD curl -fsS http://127.0.0.1:8787/healthz || exit 1
ENTRYPOINT ["/usr/bin/tini", "--", "librelog-server"]
CMD ["serve"]
