# Common development commands. Run `make help` for an overview.
COMPOSE := docker compose -f deploy/dev/compose.yaml --project-directory deploy/dev
# Matches the Postgres of the dev stack (`make dev`); the credentials are local-only defaults.
DEV_DB_USER := fedifinance
DEV_DB_PASSWORD ?= fedifinance-dev
# Rauthy of the dev stack (see deploy/rauthy and docs/identity.md); the URL is the public one (PUB_URL)
DEV_RAUTHY_PORT ?= 8081
DEV_AUTH_ISSUER ?= http://localhost:$(DEV_RAUTHY_PORT)/auth/v1
# Local-only fixed secrets (alphanumeric, exactly 64 characters; Rauthy requires that for client secrets) for the clients and API keys of the dev tenant
DEV_AI_CLIENT_SECRET ?= devaiclientsecret00000000000000000000000000000000000000000000000
DEV_BACKEND_AI_CLIENT_SECRET ?= devbackendaiclientsecret0000000000000000000000000000000000000000
DEV_BACKEND_API_KEY_SECRET ?= devbackendapikeysecret000000000000000000000000000000000000000000
DEV_PROVISION_KEY_SECRET ?= devprovisionkeysecret0000000000000000000000000000000000000000000
# Client secret of "company-sso" at the test partner IdP (deploy/dev/rauthy-partner/clients.json)
DEV_PARTNER_SSO_SECRET ?= devpartnerssoclientsecret000000000000000000000000000000000000000
# RustFS of the dev stack (bucket "data" of docs/storage.md is the dev bucket "fedifinance", user "fedifinance-data")
DEV_S3_PORT ?= 9000
DEV_MAILPIT_SMTP_PORT ?= 1025
DEV_S3_SECRET_KEY ?= fedifinance-dev
# Key that encrypts the private federation signing key in the database (docs/federation.md); local-only dev value
DEV_FEDERATION_KEY_ENCRYPTION_KEY ?= 00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff
# Second dev instance (`make dev-partner` / `make run-partner`, docs/federation.md): own database, buckets, key and port
DEV_PARTNER_PORT ?= 8090
DEV_PARTNER_DATABASE_URL ?= postgres://$(DEV_DB_USER):$(DEV_DB_PASSWORD)@127.0.0.1:5432/fedifinance_partner
DEV_PARTNER_FEDERATION_KEY_ENCRYPTION_KEY ?= ffeeddccbbaa99887766554433221100ffeeddccbbaa99887766554433221100
# Federation test stack (deploy/federation, E05-12): three instances, separate from the dev stack
FEDERATION_COMPOSE := docker compose -f deploy/federation/compose.yaml --project-directory deploy/federation
DEV_DB_HOST := 127.0.0.1:5432
DEV_DB_CREDS := $(DEV_DB_USER):$(DEV_DB_PASSWORD)
FEDIFINANCE_DATABASE_URL ?= postgres://$(DEV_DB_CREDS)@$(DEV_DB_HOST)/fedifinance
export FEDIFINANCE_DATABASE_URL

.DEFAULT_GOAL := help
.PHONY: help dev dev-idp dev-down dev-reset dev-check dev-check-idp dev-check-s3 dev-federation dev-federation-down dev-check-federation dev-demo dev-partner run-partner migrate run openapi lint test build fmt helm-lint check

help: ## Show this help
	@grep -E '^[a-z0-9-]+:.*## ' $(MAKEFILE_LIST) | awk -F':.*## ' '{printf "  %-12s %s\n", $$1, $$2}'

dev-idp: ## Render the Rauthy bootstrap files (deploy/rauthy) for the dev tenant, with the dev users
	USERS_FILE=deploy/dev/rauthy/users.json FORCE_MFA=false AI_CLIENT_SECRET=$(DEV_AI_CLIENT_SECRET) \
		BACKEND_AI_CLIENT_SECRET=$(DEV_BACKEND_AI_CLIENT_SECRET) BACKEND_API_KEY_SECRET=$(DEV_BACKEND_API_KEY_SECRET) \
		PROVISION_KEY_SECRET=$(DEV_PROVISION_KEY_SECRET) \
		bash deploy/rauthy/render-bootstrap.sh dev http://localhost:5173 deploy/dev/.generated/rauthy

dev: dev-idp ## Start the dev stack (Postgres, Rauthy + branding + partner IdP, Mailpit, S3 (RustFS), Valkey, PDFCraft), creates buckets/users and the PDFCraft token
	$(COMPOSE) up -d --wait
	cd deploy/dev && RAUTHY_PORT=$(DEV_RAUTHY_PORT) bash ./wait-for-rauthy.sh
	PROVISION_KEY_SECRET=$(DEV_PROVISION_KEY_SECRET) bash deploy/rauthy/provision.sh http://localhost:$(DEV_RAUTHY_PORT)
	PROVISION_KEY_SECRET=$(DEV_PROVISION_KEY_SECRET) bash deploy/rauthy/apply-branding.sh http://localhost:$(DEV_RAUTHY_PORT)
	PROVISION_KEY_SECRET=$(DEV_PROVISION_KEY_SECRET) IDP_CLIENT_SECRET=$(DEV_PARTNER_SSO_SECRET) \
		bash deploy/rauthy/apply-idp.sh http://localhost:$(DEV_RAUTHY_PORT) deploy/dev/rauthy/company-sso.json
	cd deploy/dev && ./init-s3.sh
	cd deploy/dev && ./init-pdfcraft-token.sh

dev-down: ## Stop the dev stack (data is kept)
	$(COMPOSE) down

dev-reset: ## Stop the dev stack and delete all its data and the PDFCraft token
	$(COMPOSE) down -v
	rm -rf deploy/dev/.secrets deploy/dev/.generated

dev-check: ## Smoke test: PDFCraft /health and POST /v1/invoices
	cd deploy/dev && ./check-pdfcraft.sh

dev-check-idp: ## SSO test: login through the partner IdP, group -> role (needs `make dev`, `make run`; once: `cd frontend && npx playwright install chromium`)
	cd frontend && CI= npx playwright test e2e/sso.e2e.ts

dev-check-s3: ## Check the protection of the dev archive bucket (Object Lock, GOVERNANCE; needs `make dev`)
	cd deploy/dev && ./check-s3.sh

dev-federation: ## Start the federation test stack: three instances f1, f2, f3 (builds the backend image; set FEDERATION_NO_BUILD=1 to use an existing one)
	$(FEDERATION_COMPOSE) up -d --wait $(if $(FEDERATION_NO_BUILD),--no-build,--build)

dev-check-federation: ## E2E test of the federation: link, sync, invoices, outage (needs `make dev-federation`)
	node --test deploy/federation/e2e.test.mjs

dev-demo: ## Demo scenario company group: holding + two subsidiaries link up, exchange invoices, report payment (starts a fresh federation stack; FEDERATION_NO_BUILD=1 reuses the image)
	$(FEDERATION_COMPOSE) down -v
	$(MAKE) dev-federation
	node deploy/federation/demo.mjs

dev-federation-down: ## Stop the federation test stack and delete its data
	$(FEDERATION_COMPOSE) down -v

migrate: ## Apply the database migrations (needs `make dev`)
	cd backend && cargo run -q -p fedifinance-api -- migrate

run: ## Run the API against the dev stack on http://localhost:8080
	cd backend && FEDIFINANCE_LOG_FORMAT=text FEDIFINANCE_AUTH_ISSUER=$(DEV_AUTH_ISSUER) \
		FEDIFINANCE_AUTH_ADMIN_API_KEY='fedifinance-backend$$$(DEV_BACKEND_API_KEY_SECRET)' \
		FEDIFINANCE_S3_ENDPOINT=http://127.0.0.1:$(DEV_S3_PORT) FEDIFINANCE_S3_DATA_BUCKET=fedifinance \
		FEDIFINANCE_S3_DATA_ACCESS_KEY_ID=fedifinance-data FEDIFINANCE_S3_DATA_SECRET_ACCESS_KEY=$(DEV_S3_SECRET_KEY) \
		FEDIFINANCE_FEDERATION_DOMAIN=localhost:8080 FEDIFINANCE_FEDERATION_ALLOW_INSECURE_HTTP=true \
		FEDIFINANCE_FEDERATION_KEY_ENCRYPTION_KEY=$(DEV_FEDERATION_KEY_ENCRYPTION_KEY) \
		FEDIFINANCE_SMTP_HOST=127.0.0.1 FEDIFINANCE_SMTP_PORT=$(DEV_MAILPIT_SMTP_PORT) FEDIFINANCE_SMTP_TLS=none \
		FEDIFINANCE_SMTP_FROM=invoices@dev.localhost \
		cargo run -p fedifinance-api -- serve

dev-partner: ## Prepare a second local instance for federation tests by hand: database, buckets, login redirect (needs `make dev`)
	cd deploy/dev && PROVISION_KEY_SECRET=$(DEV_PROVISION_KEY_SECRET) bash ./init-partner.sh http://localhost:$(DEV_RAUTHY_PORT)

run-partner: ## Run the second API on http://localhost:8090 (domain localhost:8090; needs `make dev-partner`; UI: `cd frontend && npm run dev:partner`)
	cd backend && FEDIFINANCE_DATABASE_URL=$(DEV_PARTNER_DATABASE_URL) cargo run -p fedifinance-api -- migrate
	cd backend && FEDIFINANCE_DATABASE_URL=$(DEV_PARTNER_DATABASE_URL) FEDIFINANCE_BIND_ADDR=127.0.0.1:$(DEV_PARTNER_PORT) \
		FEDIFINANCE_LOG_FORMAT=text FEDIFINANCE_AUTH_ISSUER=$(DEV_AUTH_ISSUER) \
		FEDIFINANCE_AUTH_ADMIN_API_KEY='fedifinance-backend$$$(DEV_BACKEND_API_KEY_SECRET)' \
		FEDIFINANCE_S3_ENDPOINT=http://127.0.0.1:$(DEV_S3_PORT) FEDIFINANCE_S3_DATA_BUCKET=fedifinance-partner \
		FEDIFINANCE_S3_DATA_ACCESS_KEY_ID=fedifinance-partner-data FEDIFINANCE_S3_DATA_SECRET_ACCESS_KEY=$(DEV_S3_SECRET_KEY) \
		FEDIFINANCE_FEDERATION_DOMAIN=localhost:$(DEV_PARTNER_PORT) FEDIFINANCE_FEDERATION_ALLOW_INSECURE_HTTP=true \
		FEDIFINANCE_FEDERATION_KEY_ENCRYPTION_KEY=$(DEV_PARTNER_FEDERATION_KEY_ENCRYPTION_KEY) \
		FEDIFINANCE_SMTP_HOST=127.0.0.1 FEDIFINANCE_SMTP_PORT=$(DEV_MAILPIT_SMTP_PORT) FEDIFINANCE_SMTP_TLS=none \
		FEDIFINANCE_SMTP_FROM=partner@dev.localhost \
		cargo run -p fedifinance-api -- serve

openapi: ## Regenerate backend/openapi.json and the TypeScript types of the frontend
	cd backend && cargo run -q -p fedifinance-api -- openapi > openapi.json
	cd frontend && npm run api:generate

fmt: ## Format Rust and TypeScript code
	cd backend && cargo fmt
	cd frontend && npm run format

lint: ## Lint Rust, TypeScript and the Helm chart
	cd backend && cargo fmt --check && cargo clippy --locked --workspace --all-targets -- -D warnings
	cd frontend && npm run lint
	$(MAKE) helm-lint

test: ## Run all tests
	cd backend && cargo test --locked --workspace
	cd frontend && npm test

build: ## Build backend and frontend
	cd backend && cargo build --locked --workspace
	cd frontend && npm run build

helm-lint: ## Lint the Helm charts
	helm lint deploy/helm/fedifinance

check: lint test build ## Lint, test and build everything (as in CI)
