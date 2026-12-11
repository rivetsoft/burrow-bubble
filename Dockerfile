# Burrow Bubble's image. Build it from the top of the apps repository:
#
#   docker build -f apps/burrow-bubble/Dockerfile -t burrow-bubble .
#
# or let deploy/compose.build.yaml build it. Either compiles Rust (about 4 GB of RAM, many minutes),
# so never on a production host: deploy/compose.yaml pulls the image GitHub builds instead. The program runs as its own user, keeps everything in
# /data, and listens on port 8080 for a proxy that adds HTTPS (Coolify's, Caddy, tailscale serve).

FROM rust:1-slim-trixie AS build
WORKDIR /src
COPY . .
# The cache mounts keep crates and compiled dependencies between builds on the same machine.
# Rivet's Google and Microsoft client IDs are compiled into the program when the build is given
# them as secret mounts. They are not written into a layer, and the finished image has them only
# inside the program, the same way a desktop release does. A local build:
#   docker build --secret id=RIVET_GOOGLE_CLIENT_ID,env=RIVET_GOOGLE_CLIENT_ID ...
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    --mount=type=secret,id=RIVET_GOOGLE_CLIENT_ID,required=false \
    --mount=type=secret,id=RIVET_GOOGLE_CLIENT_SECRET,required=false \
    --mount=type=secret,id=RIVET_MICROSOFT_CLIENT_ID,required=false \
    RIVET_GOOGLE_CLIENT_ID="$(cat /run/secrets/RIVET_GOOGLE_CLIENT_ID 2>/dev/null || true)" \
    RIVET_GOOGLE_CLIENT_SECRET="$(cat /run/secrets/RIVET_GOOGLE_CLIENT_SECRET 2>/dev/null || true)" \
    RIVET_MICROSOFT_CLIENT_ID="$(cat /run/secrets/RIVET_MICROSOFT_CLIENT_ID 2>/dev/null || true)" \
    cargo build --release --locked -p burrow-bubble && \
    cp target/release/burrow-bubble /usr/local/bin/burrow-bubble

# 1Password's CLI (op), which the 1Password integration runs. The version is pinned, and each
# download is checked against the sum taken when it was pinned (its op.sig also verified then,
# against 1Password's code-signing key 3FEF 9748 469A DBE1 5DA7 CA80 AC2D 6274 2012 EA22). To move
# to a new version, change all three lines together.
FROM debian:trixie-slim AS op
ARG TARGETARCH
RUN apt-get update && \
    apt-get install -y --no-install-recommends ca-certificates curl unzip && \
    version=2.43.0 && \
    case "$TARGETARCH" in \
      amd64) sum=bf8618bc435d44f024459f31c7e6c55f7497dcc4f05caf0168c59edd1facc751 ;; \
      arm64) sum=1c346b87679da8e9457a0a2895501c5a3b9289f00f3bfdfdfdffd485eddf9857 ;; \
      *) echo "There's no pinned 1Password CLI for $TARGETARCH." >&2; exit 1 ;; \
    esac && \
    curl -fsSLo /tmp/op.zip "https://cache.agilebits.com/dist/1P/op2/pkg/v$version/op_linux_${TARGETARCH}_v$version.zip" && \
    echo "$sum  /tmp/op.zip" | sha256sum -c - && \
    unzip -q /tmp/op.zip op -d /tmp/op && \
    install -m 755 /tmp/op/op /usr/local/bin/op

FROM debian:trixie-slim
# curl and brotli are how the server fetches and unpacks the engines (claude, codex, grok) when
# the owner installs them; they live in /data/tools, not in the image. podman-remote is only a
# client: it reaches the rootless Podman socket the owner may give the server for Rivets'
# computers (deploy/compose.computers.yaml), and runs no containers in this image. incus-client is
# only the incus command, which reaches the owner's Incus over HTTPS when BURROW_BUBBLE_INCUS_TOKEN
# is set, with a certificate trusted for one restricted project.
RUN apt-get update && \
    apt-get install -y --no-install-recommends ca-certificates curl brotli podman-remote incus-client && \
    rm -rf /var/lib/apt/lists/*
RUN useradd --system --uid 10001 --user-group --home-dir /data --no-create-home rivet && \
    mkdir /data && chown rivet:rivet /data && chmod 700 /data
COPY --from=build /usr/local/bin/burrow-bubble /usr/local/bin/burrow-bubble
COPY --from=op /usr/local/bin/op /usr/local/bin/op
# The program's name before December 2026, so a deploy still running the old image name with its
# old health check (rivet-cloud health) or commands (rivet-cloud reset-owner-pairing) keeps
# working. It goes away with OLD_IMAGE in burrow-bubble-image.yml, after one release.
RUN ln -s burrow-bubble /usr/local/bin/rivet-cloud
USER rivet
ENV BURROW_BUBBLE_DATA=/data \
    BURROW_BUBBLE_LISTEN=0.0.0.0:8080 \
    PATH=/data/tools/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s CMD ["burrow-bubble", "health"]
STOPSIGNAL SIGTERM
ENTRYPOINT ["burrow-bubble"]
CMD ["serve"]
