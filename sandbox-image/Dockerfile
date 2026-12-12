# Base sandbox image: the setup a treq machine gets at boot, baked in, for
# vendors that start machines from an image. A machine built from it finds
# its manifest version already recorded, so bootstrap is a no-op.
#
# bootstrap.sh and install-sshd.sh are generated; regenerate with
#   deno run --allow-read --allow-write scripts/render-sandbox-image.ts
#
# Build (from the repository root):
#   docker build -f sandbox-image/Dockerfile sandbox-image
#   docker build -f sandbox-image/Dockerfile --build-arg BASE_IMAGE=docker.io/cloudflare/sandbox:0.4.18@sha256:e7c3f55433e21be9d881c226da5b2ef1f59e72bae93aed6a99d94e95274e6ccc sandbox-image
#
# Without bin/treq the build fails: the committed bootstrap.sh resolves no
# treq release, so it refuses the PLACEHOLDER digest.
# .github/workflows/sandbox-image.yml builds and publishes it for release
# tags and nightlies with bin/treq baked in.
#
# The gateway is not started here: its placement id and secret arrive at
# runtime, and the control plane starts it (machine-setup.ts). No CMD or
# ENTRYPOINT is set, so a vendor base image keeps its own.

ARG BASE_IMAGE=ubuntu:24.04@sha256:168a88cc61bdd95c8f871e3903d4e0a525e340c2b28a70dadd6d1503ecc7c391
FROM ${BASE_IMAGE}

USER root
# A release or nightly build puts the treq binary it built in bin/; the
# bootstrap rendered for it then skips the download. Empty otherwise.
COPY bin/ /usr/local/bin/
COPY bootstrap.sh install-sshd.sh /opt/treq/
RUN rm -f /usr/local/bin/.gitkeep \
  && sh /opt/treq/bootstrap.sh \
  && sh /opt/treq/install-sshd.sh \
  && rm -rf /var/lib/apt/lists/*

# treq gateway (sshd stays on loopback).
EXPOSE 8022
