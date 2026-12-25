# syntax=docker/dockerfile:1.7
#
# k0an image: the Prism runtime, unmodified, plus k0an's identity, skills,
# plugins and the operator CLIs for MKE 4, k0rdent, Sveltos, k0s, CAPI, Flux,
# Velero and Mirantis Secure Registry.
#
# Build from the repo root (see `make image`); versions come from versions.env.

ARG PRISM_IMAGE=ghcr.io/mirantis/prism
ARG PRISM_VERSION=v2026.12.23093020
ARG RUST_VERSION=1.94.0

# k0an's Rust: the MCP tool server, plugin hook and docs builder (native), and
# the guard and fleet extensions (wasm32-wasip2). Same builder image as Prism's
# own runtime.
FROM rust:${RUST_VERSION}-trixie AS rust-build
WORKDIR /build
RUN rustup target add wasm32-wasip2
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY crates/ crates/
COPY extensions/ extensions/
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/build/target \
    --mount=type=cache,target=/build/extensions/target \
    set -eu; \
    cargo build --release --locked -p k0an-mcp -p k0an-hook; \
    cargo build --release --locked -p k0an-docs --features build; \
    (cd extensions && cargo build --release --locked --target wasm32-wasip2); \
    mkdir -p /out/bin /out/extensions; \
    cp target/release/k0an-mcp target/release/k0an-hook target/release/k0an-docs /out/bin/; \
    for ext in k0an_guard k0an_fleet; do \
      cp "extensions/target/wasm32-wasip2/release/$ext.wasm" "/out/extensions/$(echo $ext | tr _ -).wasm"; \
    done

# The product documentation search_docs reads: each source in docs-sources.yaml
# fetched at its pinned commit (or its checksummed site index) and cut into
# passages. A stage of its own, so the bundles are rebuilt only when the
# manifest or the builder changes. K0AN_DOCS=off skips it (offline builds);
# search_docs then says no documentation is installed.
FROM rust-build AS docs
ARG K0AN_DOCS=on
COPY docs-sources.yaml ./
RUN --mount=type=cache,target=/var/cache/k0an-docs \
    set -eu; mkdir -p /out/docs; \
    if [ "$K0AN_DOCS" = "on" ]; then \
      /out/bin/k0an-docs build --manifest docs-sources.yaml --out /out/docs --checkouts /var/cache/k0an-docs; \
      /out/bin/k0an-docs list --bundles /out/docs; \
    fi

FROM ${PRISM_IMAGE}:${PRISM_VERSION}

ARG PRISM_VERSION
ARG HELM_VERSION
ARG K0SCTL_VERSION
ARG CLUSTERCTL_VERSION
ARG FLUX_VERSION
ARG SVELTOSCTL_VERSION
ARG VELERO_VERSION
ARG ORAS_VERSION
ARG MKECTL_VERSION
ARG PIP_VERSION
ARG K0AN_VERSION=dev

USER root

# Operator CLIs, the same way Prism installs its own: mise, pinned in the system
# config /etc/mise/config.toml, installed outside HOME (HOME is the volume).
RUN --mount=type=secret,id=github_token,required=false \
    --mount=type=cache,target=/root/.cache/mise \
    set -eu; \
    export MISE_DATA_DIR=/usr/local/share/mise MISE_CACHE_DIR=/root/.cache/mise; \
    GITHUB_TOKEN="$(cat /run/secrets/github_token 2>/dev/null || true)"; \
    export GITHUB_TOKEN MISE_GITHUB_TOKEN="$GITHUB_TOKEN" AQUA_GITHUB_TOKEN="$GITHUB_TOKEN"; \
    for attempt in 1 2 3; do \
      mise use --pin --path /etc/mise/config.toml \
        "helm@${HELM_VERSION}" \
        "k0sctl@${K0SCTL_VERSION}" \
        "clusterctl@${CLUSTERCTL_VERSION}" \
        "flux2@${FLUX_VERSION}" \
        "velero@${VELERO_VERSION}" \
        "oras@${ORAS_VERSION}" \
        "github:projectsveltos/sveltosctl@v${SVELTOSCTL_VERSION}" \
        "github:MirantisContainers/mke-release[asset_pattern=mkectl_linux_*.tar.gz,bin=mkectl]@v${MKECTL_VERSION}" \
      && break; \
      [ "$attempt" -eq 3 ] && exit 1; \
      sleep 10; \
    done; \
    mise reshim; \
    for bin in helm k0sctl clusterctl flux velero oras sveltosctl mkectl; do \
      test -x "/usr/local/share/mise/shims/$bin" || { echo "missing $bin"; exit 1; }; \
    done

# The base image's pip vendors an old certifi (CVE-2026-144304); this pip vendors
# the fixed one.
RUN set -eu; \
    for py in /usr/local/share/mise/installs/python/*/bin/python3; do \
      [ -L "${py%/bin/python3}" ] && continue; \
      "$py" -m pip install --no-cache-dir --disable-pip-version-check "pip==${PIP_VERSION}"; \
    done

# The k0an bundle, read-only. k0an-entrypoint.sh syncs skills and plugins into the
# data dir at boot; each folder gets a .k0an-managed marker with a digest of its
# contents, so the sync replaces only what changed.
COPY seed/ /opt/k0an/seed/
COPY skills/ /opt/k0an/skills/
COPY plugins/ /opt/k0an/plugins/
COPY webhooks/ /opt/k0an/webhooks/
COPY --chmod=0755 image/k0an-entrypoint.sh /opt/k0an/bin/k0an-entrypoint.sh
COPY --from=rust-build --chmod=0755 /out/bin/ /usr/local/bin/
COPY --from=rust-build /out/extensions/ /opt/k0an/extensions/
COPY --from=docs /out/docs/ /opt/k0an/docs/
RUN set -eu; \
    for kind in skills plugins; do \
      for dir in /opt/k0an/$kind/*/; do \
        [ -d "$dir" ] || continue; \
        rm -f "$dir/.k0an-managed"; \
        (cd "$dir" && find . -type f ! -name .k0an-managed -print0 | sort -z | xargs -0 -r sha256sum | sha256sum | cut -c1-64) > "$dir/.k0an-managed"; \
      done; \
    done; \
    echo "${K0AN_VERSION}" > /opt/k0an/VERSION; \
    chmod -R a+rX,go-w /opt/k0an

ENV AGENT_NAME=k0an \
    PRISM_WORKSPACE_SEED_DIR=/opt/k0an/seed \
    K0AN_HOME=/opt/k0an \
    K0AN_DOCS_DIR=/opt/k0an/docs \
    K0AN_VERSION=${K0AN_VERSION}

LABEL org.opencontainers.image.title="k0an" \
      org.opencontainers.image.description="k0an: Mirantis platform operations agent (MKE 4, k0rdent, Sveltos, k0s, CAPI, MSR), built on Prism" \
      org.opencontainers.image.vendor="Mirantis" \
      org.opencontainers.image.version="${K0AN_VERSION}" \
      org.opencontainers.image.source="https://github.com/wrkode/k0an" \
      io.mirantis.k0an.prism-version="${PRISM_VERSION}"

USER node
ENTRYPOINT ["/usr/bin/tini", "--"]
CMD ["/opt/k0an/bin/k0an-entrypoint.sh"]
