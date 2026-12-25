include versions.env
export

IMAGE ?= ghcr.io/wrkode/k0an-agent
TAG ?= dev
K0AN_VERSION ?= $(TAG)
PLATFORM ?=
GH_SECRET = --secret id=github_token,env=GITHUB_TOKEN
K0AN_DOCS ?= on
BUILD_ARGS = \
	--build-arg K0AN_DOCS=$(K0AN_DOCS) \
	--build-arg PRISM_IMAGE=$(PRISM_IMAGE) \
	--build-arg PRISM_VERSION=$(PRISM_VERSION) \
	--build-arg RUST_VERSION=$(RUST_VERSION) \
	--build-arg HELM_VERSION=$(HELM_VERSION) \
	--build-arg K0SCTL_VERSION=$(K0SCTL_VERSION) \
	--build-arg CLUSTERCTL_VERSION=$(CLUSTERCTL_VERSION) \
	--build-arg FLUX_VERSION=$(FLUX_VERSION) \
	--build-arg SVELTOSCTL_VERSION=$(SVELTOSCTL_VERSION) \
	--build-arg VELERO_VERSION=$(VELERO_VERSION) \
	--build-arg ORAS_VERSION=$(ORAS_VERSION) \
	--build-arg MKECTL_VERSION=$(MKECTL_VERSION) \
	--build-arg PIP_VERSION=$(PIP_VERSION) \
	--build-arg K0AN_VERSION=$(K0AN_VERSION)

.PHONY: help image run stop soak e2e-web bump-prism release-notes lab-alertmanager lab-up lab-down lab-kubeconfig lint test check-bundle helm-lint

help: ## Show targets
	@grep -hE '^[a-z-]+:.*## ' $(MAKEFILE_LIST) | awk -F':.*## ' '{printf "  %-16s %s\n", $$1, $$2}'

image: ## Build the k0an image ($(IMAGE):$(TAG)); K0AN_DOCS=off skips the docs bundles
	docker build $(if $(PLATFORM),--platform $(PLATFORM)) $(BUILD_ARGS) \
		$(if $(GITHUB_TOKEN),$(GH_SECRET)) \
		-f image/Dockerfile -t $(IMAGE):$(TAG) .

docs-bundles: ## Build the docs bundles into ./.docs (search_docs; K0AN_DOCS_DIR=.docs for a local k0an-mcp)
	cargo run -q -p k0an-docs --features build -- build --manifest docs-sources.yaml --out .docs --checkouts .docs/.checkouts

e2e: ## End-to-end test of $(IMAGE):$(TAG) in the real runtime with the scripted test model (needs the lab)
	IMAGE=$(IMAGE):$(TAG) ./lab/scripts/e2e.sh

e2e-web: ## Browser tests (e2e/, Gherkin) of $(IMAGE):$(TAG) with the scripted test model (needs the lab; once: cd e2e && npm ci && npx playwright install chromium --only-shell)
	IMAGE=$(IMAGE):$(TAG) ./lab/scripts/e2e-web.sh

soak: ## Soak $(IMAGE):$(TAG) with the scripted test model: faults, sweeps, alerts, a restart (MINUTES=30)
	IMAGE=$(IMAGE):$(TAG) ./lab/scripts/soak.sh

bump-prism: ## Move to another Prism release: make bump-prism TO=<tag> (or TO=--latest; DRY=1 reports only)
	./scripts/bump-prism.sh $(TO) $(if $(DRY),--dry-run)

release-notes: ## Print the CHANGELOG section of a release: make release-notes TAG=v0.1.0
	./scripts/release-notes.sh $(TAG)

lab-alertmanager: ## Start the lab Alertmanager (for the fleet poll trigger)
	./lab/scripts/alertmanager.sh up

run: ## Run k0an locally on :3003 against the lab (needs an LLM credential in .env)
	./lab/scripts/run-k0an.sh

stop: ## Stop the local k0an container
	-docker rm -f k0an

lab-up: ## Create the lab: kind management cluster with k0rdent
	./lab/scripts/lab-up.sh

lab-down: ## Delete the lab clusters
	./lab/scripts/lab-down.sh

lab-kubeconfig: ## Write the k0an-reader kubeconfig for the lab to lab/.k0an-kubeconfig
	./lab/scripts/k0an-kubeconfig.sh

lint: ## Shell, YAML and bundle checks
	shellcheck image/*.sh lab/scripts/*.sh scripts/*.sh $(wildcard lab/faults/*.sh)
	./scripts/check-bundle.py

check-bundle: ## Validate seed docs, skills and plugin manifests
	./scripts/check-bundle.py

helm-lint: ## Lint the chart and check its RBAC copies match deploy/rbac
	./scripts/sync-chart-rbac.sh --check
	helm lint charts/k0an
	helm template k0an charts/k0an --set clusterAccess.rbac.childAccessNamespaces={a} \
		--set clusterAccess.rbac.operatorNamespaces={a} | kubectl apply --dry-run=client -f - >/dev/null

test: lint ## Run the image smoke test
	./scripts/smoke-test.sh $(IMAGE):$(TAG)
