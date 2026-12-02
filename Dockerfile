# Rivet Cloud's image. Build it from the top of the apps repository:
#
#   docker build -f apps/rivet-cloud/Dockerfile -t rivet-cloud .
#
# or let deploy/compose.build.yaml build it. Either compiles Rust (about 4 GB of RAM, many minutes),
# so never on a production host: deploy/compose.yaml pulls the image GitHub builds instead. The program runs as its own user, keeps everything in
# /data, and listens on port 8080 for a proxy that adds HTTPS (Coolify's, Caddy, tailscale serve).

FROM rust:1-slim-trixie AS build
WORKDIR /src
COPY . .
# The cache mounts keep crates and compiled dependencies between builds on the same machine.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p rivet-cloud && \
    cp target/release/rivet-cloud /usr/local/bin/rivet-cloud

FROM debian:trixie-slim
# curl and brotli are how the server fetches and unpacks the engines (claude, codex, grok) when
# the owner installs them; they live in /data/tools, not in the image.
RUN apt-get update && \
    apt-get install -y --no-install-recommends ca-certificates curl brotli && \
    rm -rf /var/lib/apt/lists/*
RUN useradd --system --uid 10001 --user-group --home-dir /data --no-create-home rivet && \
    mkdir /data && chown rivet:rivet /data && chmod 700 /data
COPY --from=build /usr/local/bin/rivet-cloud /usr/local/bin/rivet-cloud
USER rivet
ENV RIVET_CLOUD_DATA=/data \
    RIVET_CLOUD_LISTEN=0.0.0.0:8080 \
    PATH=/data/tools/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s CMD ["rivet-cloud", "health"]
STOPSIGNAL SIGTERM
ENTRYPOINT ["rivet-cloud"]
CMD ["serve"]
