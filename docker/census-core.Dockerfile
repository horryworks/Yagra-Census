# syntax=docker/dockerfile:1
# census-core image. Built from the repository root:
#   docker build -f docker/census-core.Dockerfile -t census-core:dev .
#
# The build and runtime bases are pinned as a pair, as in Yagra: the binary links against the
# build image's glibc, so a newer build base (the moving `rust:<x>-slim` is trixie) produces a
# binary that dies at start-up with `GLIBC_2.xx not found` on bookworm. Bump both together.

FROM rust:1.90-slim-bookworm AS build
WORKDIR /app
ARG SOURCE_REF=unknown
# How the image was made (ADR-025 decision 10): `release` only when /release builds a tag; every
# other build, including /flashdeploy, is `dev`. The Upgrade page and its post-upgrade check read it.
ARG BUILD_PROFILE=dev
RUN echo "${SOURCE_REF}" > /etc/census-source-ref \
 && echo "${BUILD_PROFILE}" > /etc/census-build-profile
COPY . .
# The id keeps this apart from Yagra's cache of the same path: sharing one made each build wait for the
# other.
RUN --mount=type=cache,id=census-target,target=/app/target \
    --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    cargo build --release --locked --bin census-core \
    && cp target/release/census-core /app/census-core

FROM debian:bookworm-slim AS runtime
LABEL org.opencontainers.image.source=https://github.com/horryworks/Yagra-Census
RUN apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get upgrade -y --no-install-recommends \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
# A fixed uid/gid so a mounted volume's ownership means the same thing on every host.
RUN groupadd -r -g 10001 census \
 && useradd -r -u 10001 -g 10001 census
COPY --from=build /etc/census-source-ref /etc/census-source-ref
COPY --from=build /etc/census-build-profile /etc/census-build-profile
COPY --from=build /app/census-core /usr/local/bin/census-core
# The composition this version runs with, and the example of its settings: an upgrade takes them
# from the target image, so the two never drift apart (ADR-025 decision 6).
COPY docker-compose.deploy.yml census.env.example docker/census-upgrade.sh /usr/share/census/
# A new volume mounted here takes this directory's owner, so that core can write its requests.
RUN install -d -o 10001 -g 10001 /data/upgrade-request
USER census
ENV CENSUS_API_ADDR=0.0.0.0:8180
EXPOSE 8180
# No curl in the image: the binary probes its own /healthz.
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 \
    CMD ["/usr/local/bin/census-core", "healthcheck"]
ENTRYPOINT ["/usr/local/bin/census-core"]
