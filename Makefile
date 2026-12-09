# Common development commands. Run `make help` for an overview.
COMPOSE := docker compose -f deploy/dev/compose.yaml --project-directory deploy/dev
# Matches the Postgres of the dev stack (`make dev`); the credentials are local-only defaults.
DEV_DB_USER := fedifinance
DEV_DB_PASSWORD ?= fedifinance-dev
# Realm "dev" of the Keycloak of the dev stack (see deploy/keycloak and docs/identity.md)
DEV_AUTH_ISSUER ?= http://localhost:8081/realms/dev
DEV_AI_CLIENT_SECRET ?= dev-ai-client-secret-0000
DEV_BACKEND_CLIENT_SECRET ?= dev-backend-client-secret-0000
DEV_BACKEND_AI_CLIENT_SECRET ?= dev-backend-ai-client-secret-0000
# SeaweedFS of the dev stack (bucket "data" of docs/storage.md is the dev bucket "fedifinance")
DEV_S3_PORT ?= 9000
DEV_S3_SECRET_KEY ?= fedifinance-dev
FEDIFINANCE_DATABASE_URL ?= postgres://$(DEV_DB_USER):$(DEV_DB_PASSWORD)@127.0.0.1:5432/fedifinance
export FEDIFINANCE_DATABASE_URL

.DEFAULT_GOAL := help
.PHONY: help dev dev-realm dev-down dev-reset dev-check dev-check-idp migrate run openapi lint test build fmt helm-lint check

help: ## Show this help
	@grep -E '^[a-z-]+:.*## ' $(MAKEFILE_LIST) | awk -F':.*## ' '{printf "  %-12s %s\n", $$1, $$2}'

dev-realm: ## Render the Keycloak dev realms (deploy/keycloak): "dev" with users + brokered IdP, and "partner-idp"
	mkdir -p deploy/dev/.generated
	DEFAULT_TOTP=false USERS_FILE=deploy/dev/keycloak/dev-users.json IDP_FILE=deploy/dev/keycloak/dev-idp.json \
		AI_CLIENT_SECRET=$(DEV_AI_CLIENT_SECRET) BACKEND_CLIENT_SECRET=$(DEV_BACKEND_CLIENT_SECRET) \
		BACKEND_AI_CLIENT_SECRET=$(DEV_BACKEND_AI_CLIENT_SECRET) \
		deploy/keycloak/render-realm.sh dev http://localhost:5173 > deploy/dev/.generated/realm-dev.json
	cp deploy/dev/keycloak/partner-idp-realm.json deploy/dev/.generated/realm-partner-idp.json

dev: dev-realm ## Start the dev stack (Postgres, Keycloak, S3, Valkey, PDFCraft) and create the PDFCraft token
	$(COMPOSE) up -d --wait
	cd deploy/dev && ./init-pdfcraft-token.sh

dev-down: ## Stop the dev stack (data is kept)
	$(COMPOSE) down

dev-reset: ## Stop the dev stack and delete all its data and the PDFCraft token
	$(COMPOSE) down -v
	rm -rf deploy/dev/.secrets deploy/dev/.generated

dev-check: ## Smoke test: PDFCraft /health and POST /v1/invoices
	cd deploy/dev && ./check-pdfcraft.sh

dev-check-idp: ## Test: login through the external IdP (partner-idp) -> role -> GET /api/v1/me (needs `make dev` and `make run`)
	cd deploy/dev && ./check-idp.sh

migrate: ## Apply the database migrations (needs `make dev`)
	cd backend && cargo run -q -p fedifinance-api -- migrate

run: ## Run the API against the dev stack on http://localhost:8080
	cd backend && FEDIFINANCE_LOG_FORMAT=text FEDIFINANCE_AUTH_ISSUER=$(DEV_AUTH_ISSUER) \
		FEDIFINANCE_AUTH_ADMIN_CLIENT_ID=fedifinance-backend FEDIFINANCE_AUTH_ADMIN_CLIENT_SECRET=$(DEV_BACKEND_CLIENT_SECRET) \
		FEDIFINANCE_S3_ENDPOINT=http://127.0.0.1:$(DEV_S3_PORT) FEDIFINANCE_S3_DATA_BUCKET=fedifinance \
		FEDIFINANCE_S3_DATA_ACCESS_KEY_ID=fedifinance FEDIFINANCE_S3_DATA_SECRET_ACCESS_KEY=$(DEV_S3_SECRET_KEY) \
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
