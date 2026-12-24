# Development

You need Docker (8 GiB of memory or more), kind, kubectl, helm, Node 24 or later, and Rust. `rustup` picks up the
Rust version from `rust-toolchain.toml`. Run `make help` to list the targets.

## Build and test

```bash
make image             # the k0an image
make test              # lint, chart and bundle checks
cargo test --workspace
```

## Lab

The lab is a kind cluster with k0rdent and known faults:

```bash
make lab-up
lab/faults/inject.sh
cp .env.example .env   # then add a model credential
make run               # http://localhost:3003
```

## End-to-end tests

These tests run the real runtime with a scripted test model ([lab/scripted-llm](../lab/scripted-llm)), so they
need no model credential.

| Command | What it covers |
|---|---|
| `make e2e` | Tools, guard, approvals, Fleet page, alert webhook, unattended runs |
| `make e2e-web` | Browser tests in Gherkin ([e2e/](../e2e)). Install them once: `cd e2e && npm ci && npx playwright install chromium --only-shell` |
| `make soak` | Faults come and go, alerts fire and resolve, and the container restarts. Runs 30 minutes by default; set `MINUTES=` to change it |
| `node evals/run.ts --runs 3 --min 0.9` | Live evals against a real model (needs `make run`) |

The nightly workflow runs all of these. It runs the live evals only when a repository secret `ANTHROPIC_API_KEY`,
or `AWS_BEARER_TOKEN_BEDROCK` with an `AWS_REGION` variable, is set.

## Contributing

Sign off every commit (`git commit -s`), as the [DCO](https://developercertificate.org/) asks; CI checks this on
pull requests. Add user-visible changes under **Unreleased** in [CHANGELOG.md](../CHANGELOG.md).

## Releases

1. Rename **Unreleased** in `CHANGELOG.md` to the version, for example `## v0.1.0`, and merge to `main`.
2. Push a signed tag from `main`: `git tag -s v0.1.0 -m v0.1.0 && git push origin v0.1.0`.

The release workflow first checks that the tag is semver and is on `main`, then reruns CI. It builds the image for
amd64 and arm64 and scans it with Trivy; it fails on fixable critical vulnerabilities. It then pushes the image and
the chart and signs both with cosign (keyless). It attaches SBOMs, build provenance and checksums, verifies the
signatures, and publishes the release with the changelog section as its notes. Tags with a pre-release suffix
(`-rc.1`) are published as pre-releases and don't move `latest`.

## Moving to another Prism release

```bash
make bump-prism TO=--latest DRY=1
make bump-prism TO=<tag>
```

The script checks the release's image and extension interface, then rewrites every pin. After that, rerun the image,
e2e and soak checks.
