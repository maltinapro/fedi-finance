# AGENTS.md

Instructions for AI coding agents (and humans) working in this repository.
**Keep this file up to date**: whenever structure, commands, conventions or the roadmap change, update it in the same PR.

## Project

**FediFinance** is a federated, GoBD-compliant accounting software. Every company runs its own FediFinance server;
servers exchange master data and business documents (e.g. invoices) with each other via **ActivityPub**, similar to Mastodon.
Business partners are found via their domain (e.g. `f1.com`) and linked automatically.

Key characteristics:

- Federation via ActivityPub (WebFinger, HTTP Signatures, custom business vocabulary); optional Peppol bridge for partners without FediFinance (Phase 2, E18; transports sit behind a `DocumentTransport` abstraction).
- GoBD-compliant bookkeeping for the supported legal forms; PDFs are rendered by [PDFCraft](https://github.com/maltinapro/pdfcraft) (stateless, called via its REST API `/v1`) and stored immutably by FediFinance, archived according to retention periods.
- UI in Material Design 3, reusing PDFCraft's design system (tokens, components, icons) and paper-first document editor.
- Bank account connection, roles/permissions, login + SSO (Rauthy, one instance per tenant).
- GDPR by design: store only the data that is necessary.
- Per-customer AI assistant with its own data silo (RAG first, optional per-tenant LoRA adapters).
- Single-tenant-per-namespace deployment on Kubernetes via Helm; backups with Velero; full data export as archive.
- Only open source infrastructure software.

Tech stack: Rust (backend), TypeScript/React + Vite (frontend, same stack as PDFCraft), Node.js (tooling, optional AI gateway), PostgreSQL, Rauthy,
S3 document storage (buckets `data` + `archive` with Object Lock; RustFS in dev and in the cluster), Helm/Kubernetes (k3s, local SSDs, services replicate themselves via CloudNativePG/RustFS), vLLM (later on NVIDIA Ampere GPUs).

Status: **foundation (E00), backend skeleton (E01), identity (E02, E22: Rauthy) and frontend skeleton (E03; E2E/screenshots and design drift check included) done, E04 master data done except E04-04 (needs E05)** – repository skeleton, CI, dev environment, Rust backend (HTTP, Postgres, migrations, OpenAPI, audit log, job queue, image), Rauthy login + JWT validation + roles/permissions (`GET /api/v1/me`), user management via the Rauthy admin API (`/api/v1/users`), outbound service auth (`AppState.outbound`), versioned master data (company, partners, articles: `/api/v1/company`, `/partners`, `/articles`, `/tenant`); import/export (`/partners/import`, `/partners/export`, `/import/pdfcraft`), VAT-ID checks (`/vat-checks`, optional VIES via `FEDIFINANCE_VIES_URL`), notifications (`/notifications`), logo/signature in the S3 bucket `data` (`/company/logo`, `/company/signature`, `/tenant/logo`; own SigV4 client `api/src/storage.rs`, optional via `FEDIFINANCE_S3_*`), the onboarding wizard (`/setup`) and the master data UI; federation discovery (E05-03: `/.well-known/webfinger`, `/.well-known/nodeinfo`, `/nodeinfo/2.1`, `/actor`, optional via `FEDIFINANCE_FEDERATION_DOMAIN`, plus the discovery client `federation::Discovery`; E05-04: instance signing key, encrypted at rest, rotation via `/api/v1/federation/keys`); no bookkeeping yet. The concept lives in `docs/`, the work breakdown in `docs/epics/`.

## Where to find what

| Path | Content |
| --- | --- |
| `README.md` | Short overview |
| `docs/README.md` | Documentation index |
| `docs/architecture.md` | Architecture, components, tenancy model |
| `docs/backend.md` | Rust backend: crates/layers, configuration, API conventions (problem details, pagination, `/api/v1`), OpenAPI + TS types, audit log, jobs, tests, image |
| `docs/identity.md` | Rauthy topology (one instance per tenant), configuration as code, login page branding, token validation, role/permission matrix (kept in sync with `fedifinance_domain::auth`), IdP brokering, MFA |
| `docs/frontend.md` | Frontend: stack decisions, `frontend/src` layout, runtime `config.json`, OIDC login flow, navigation/permissions, container image |
| `docs/federation.md` | ActivityPub design, the library/signature ADR (E05-01: own implementation on axum/`ring`, RFC 9421 + Ed25519, no `activitypub_federation`) and Discovery (E05-03: endpoints, public actor view, discovery client + cache, same-origin rules) |
| `docs/vocabulary.md` | Open spec of the FediFinance vocabulary `ns/v1` (E05-02): JSON-LD context, `ff:Company`/`ff:Invoice`/`ff:InvoiceStatus`, activities, versioning; files in `docs/ns/v1/` (`context.jsonld`, `schema/*.schema.json`, `examples/`), checked by `frontend/src/vocabulary.test.mjs`; change spec, files and test together |
| `docs/peppol.md` | Peppol als optionaler Transportweg neben ActivityPub (Kanalwahl, Betriebsmodelle A/B/C, UBL-Pflicht/CII optional, MLS, geprüfter Stand, Epic E18) |
| `docs/elster.md` | ELSTER-Anbindung über ERiC (einzige Ausnahme vom OSS-Grundsatz, Hersteller-ID beim Betreiber, Zertifikat des Unternehmens, `elster-service`, Epic E21) |
| `docs/compliance.md` | GoBD, retention, GDPR, e-invoicing |
| `docs/ai.md` | AI concept and model recommendation |
| `docs/storage.md` | Storage: S3-only app contract, buckets `data`/`archive`, credentials provisioning, self-replicating services on local SSDs (CloudNativePG, RustFS; min. 3 Nodes), offsite backup, offboarding |
| `docs/operations.md` | Kubernetes (k3s), node platform (planned: 3× Dell PowerEdge R340/R350/R360 1U single-socket 8×2.5" SFF, native Linux; Mac mini only fallback), Helm, backup, export |
| `docs/pdfcraft.md` | PDFCraft features, REST integration, operation, frontend strategy, upstream requirements (R1–R11) |
| `docs/design.md` | Design guide (Material Design 3, adopted from PDFCraft; only FediFinance additions/deviations) |
| `docs/market.md` | Markt- und Wettbewerbsanalyse (DATEV, Odoo, sevDesk, Lexware, Haben u. a.), Alleinstellungsmerkmale, Positionierung, Zielgruppen, Roadmap-Folgerungen |
| `docs/decisions.md` | Decisions made and open questions |
| `docs/roadmap.md` | Epic overview, order, status |
| `docs/epics/` | One file per epic with its issues/tasks |
| `assets/logo.svg` | Project logo |

Code layout: `backend/` (Cargo workspace, crates in `backend/crates/`: `domain` (no framework deps; roles/permissions in `auth`, master-data validators in `masterdata`), `common` (config), `federation` (no web framework: `Domain`, WebFinger JRD, NodeInfo 2.1, actor `ff:Company` + validation; used by `common` and `api`), `infra` (Postgres, migrations in `crates/infra/migrations/`, audit log, jobs, versioned master data in `masterdata`), `api` (Axum binary `fedifinance-api`; `src/auth/` = JWT/JWKS verifier + `Authenticated` extractor, outbound HTTP client, service-token provider and Rauthy admin client (`RauthyAdmin`, API key); `src/users.rs` = user management; `src/company.rs`, `src/partners.rs`, `src/articles.rs` + shared `src/masterdata.rs` = master data endpoints; `src/import.rs` = CSV/PDFCraft import + export; `src/branding.rs` = logo/signature upload + download; `src/storage.rs` = S3 `DataStore` (SigV4 with `ring`); `src/vat.rs` = VAT-ID checks; `src/notifications.rs`; `src/federation/` = discovery endpoints (`mod.rs`) and client with cache (`discovery.rs`), key manager (`keys.rs`) and key endpoints (`admin.rs`); infra also has `vat_checks`, `notifications`; domain has `csv`); committed spec `backend/openapi.json`; `backend/Dockerfile`), `frontend/` (TypeScript/React/Vite; `src/design/` = design system copied from PDFCraft, Prettier-ignored, source commit in `UPSTREAM.md`; `src/auth/` = OIDC login + guards, `src/api/` = openapi-fetch client + `/me`, `src/i18n/` = typed de/en catalog, `src/components/` = shell, `src/ui/` = form/table building blocks, `src/pages/`, `src/nav.ts`; runtime config `public/config.json`; `Dockerfile` = unprivileged nginx),
`deploy/helm/fedifinance/` (Helm chart), `deploy/rauthy/` (Rauthy config, bootstrap JSON, `render-bootstrap.sh`, `provision.sh`, `apply-branding.sh`, `apply-idp.sh`, `idp/` = external OIDC provider example, `branding/` = theme, login CSS, nginx branding proxy), `deploy/rustfs/` (per-tenant S3 provisioning as code for RustFS: `provision-tenant.sh`, `check-archive.sh`, `policies/`, `lifecycle/`; tested by `backend/crates/api/tests/s3_policies.rs`), `deploy/dev/` (docker compose dev stack, scripts, sample payload), `ai/` (AI gateway, evaluation; placeholder).
CI: `.github/workflows/ci.yml` (Rust, cargo-deny, frontend, frontend-e2e, design-drift (non-blocking), frontend-image, Helm, dev-compose validation, gitleaks, Markdown link check) and `pr-title.yml` (Conventional Commits). Renovate (`renovate.json` in the repository root, same setup as PDFCraft; needs the Renovate GitHub App installed on the repository) keeps cargo, npm, actions and compose images current; `CODEOWNERS` and the PR template live in `.github/`.

## Working with epics

- Each epic is `docs/epics/EXX-name.md`; issues inside have IDs like `E05-03` and a checkbox status.
- Work **one epic (or part of an epic) per session/PR**. Start by reading the epic, its dependencies and `docs/decisions.md`.
- When finishing issues: tick the checkboxes in the epic, update the status table in `docs/roadmap.md`, and update affected docs.
- GitHub issues mirror the epics (epic issue + one sub-issue per task; labels `epic`, `task`, `phase-N`) and are created phase by phase; see `docs/epics/README.md` and `docs/roadmap.md`. Reference the task issue in the PR (`Closes #N`).
- **Sub-issue workflow:** work through an epic sub-issue by sub-issue (in the order of the epic, respecting dependencies). For every sub-issue:
  0. **Set the sub-issue to "In progress" when you start working on it**, before the first edit (one issue at a time). The cloud agent's tools cannot set the project status field (`issue_write` has no status parameter, there is no issue field), so add the label `in progress` instead; the maintainer's project automation maps it, and closing (state `completed`) means "Done". Remove the label when you close the issue.
  1. look up its GitHub issue number (sub-issues of the epic issue) and read issue + epic entry;
  2. implement it completely (code, tests, docs), then tick its checkbox (`[x]`) in the epic file and add a short implementation note;
  3. close it: add a separate `Closes #N` line for **each** finished sub-issue to the PR description (GitHub closes them on merge; the epic issue gets `Closes #N` only when all its sub-issues are done). If a sub-issue is finished without a PR, close it directly with a comment pointing to the commit.
  4. Only close what is really done. Partially done items stay open (`[~]` in the epic, issue stays open with a comment on what is missing). Remnants that depend on a later epic are moved into that epic's file (with a note in both places), and then the original sub-issue can be closed.
  5. **The agent closes finished issues itself**, without being asked: as soon as a sub-issue is really done (implemented, tests green, epic checkbox ticked), close it on GitHub (state `completed` = "Done", and remove the label `in progress`) with a comment that points to the PR or commit, so that the open issues always show what is left. Do this even while the PR is still open or a draft (the comment says so). Also write `Closes #N` for it in the PR description. Never close the epic issue before all of its sub-issues are done, and never let the PR carry `Closes`/`Fixes` for the epic earlier (remove or replace an automatically added `Fixes #<epic>` line).
  6. Before finishing a session, check which sub-issues of the epic are still open and list them (with the reason) in the PR description.
- **One PR per sub-issue (optional, stacked):** if an epic is large, a separate PR per sub-issue is allowed and preferred for review. Stack them: the first PR targets `main`, each following PR branches from and targets the previous PR's branch (name e.g. `e04/02-onboarding`, `e04/13-logo`). Each PR carries `Closes #N` only for its own sub-issue and mentions its base PR (`Depends on #M`) in the description. Merge bottom-up. Squash-merging a lower PR rewrites the commits the upper branches are built on and causes conflicts, so merge stacked PRs with "Create a merge commit" or "Rebase and merge" (or use GitHub's native stack merge) and keep the history linear; only a PR that is not part of a stack is squashed. Small, tightly coupled sub-issues may share one PR (with one `Closes #N` line each).
  - Always create a stacked branch from the **tip** of the previous PR's branch (never rebuild it from an older `main` and never copy commits), so that it is a descendant of its base. Otherwise GitHub reports `dirty`/"no new commits" and the base cannot be changed.
  - Generated files (`backend/openapi.json`, `frontend/src/api/schema.d.ts`) are never merged by hand: after a merge or rebase run `make openapi` and commit the result. Epic files, `docs/roadmap.md` and `AGENTS.md` conflict most often, so keep edits there small and resolve them by keeping both sides' status lines.
  - If the base PR is changed or merged, merge the base branch into the next branch locally (`git merge origin/<base>`), resolve, and push; do not recreate the branch. The cloud agent cannot update stacked branches (`update_pull_request_branch` returns 403) or force-push, so the maintainer does this locally or the epic uses a single PR instead.
- If scope changes, edit the epic instead of silently deviating; record important decisions in `docs/decisions.md`.
- Legal topics (GoBD, tax, retention) are implemented to the best knowledge but must be flagged for review by a tax advisor.

## Conventions

- Write pull request titles/descriptions and commit messages in English.
- Docs and epics are written in German; code, identifiers and code comments in English.
- Keep `README.md` (short overview) and `docs/` (details) up to date: whenever a change affects setup, architecture, project structure, features, API, configuration or the tech stack, update the affected file in the same PR. Keep the README short; put details in `docs/`.
- Work in one PR per roadmap step, branched from the latest `main`, so each step can be tested locally.
- PR titles must follow Conventional Commits (e.g. `feat: ...`), because PRs are squash-merged and the title becomes the commit message.
- No per-file license headers: the license is `LICENSE` (MIT, provisional, see `docs/decisions.md` #8) and manifests carry `license = "MIT"`.
- Use open source components only (OSI-approved licenses) for infrastructure and dependencies; check licenses before adding a dependency. Sole exception: ERiC for ELSTER, isolated in the optional `elster-service`, never committed or baked into published images (`docs/elster.md`).
- Never commit secrets. Collect only data that is required (GDPR data minimisation).
- Backend conventions (details in `docs/backend.md`): errors are RFC 9457 problems, endpoints live under `/api/v1`, SQL is literal text with bind parameters (SQLx 0.9), new migrations are added, never edited; change an endpoint → run `make openapi`; keep `cargo deny check` green (no `chrono`, no Webpki-roots data); auth: role/permission changes go into `fedifinance_domain::auth` *and* the matrix in `docs/identity.md` *and* `deploy/rauthy/bootstrap/roles.json` (`tests/idp_bootstrap.rs` keeps them equal); every non-public endpoint takes the `Authenticated` extractor and checks a `Permission`.
- Booked data is never modified in place (GoBD immutability): corrections are done via reversal entries.
- All PDFs come from PDFCraft via the backend; the browser never holds a PDFCraft token. Issued PDFs are rendered once at release and never re-rendered (`docs/pdfcraft.md`).
- UI changes follow `docs/design.md` and the PDFCraft design guide; code copied from PDFCraft (MIT) keeps a source note; deviations are documented in `docs/design.md`.
- When PDFCraft changes (new version, features, design), update `docs/pdfcraft.md` (checked commit, feature table, requirements).

## Build / test commands

Run from the repository root; `make help` lists all targets. `make check` runs what CI runs (except cargo-deny, gitleaks, link check).

| Command | What it does |
| --- | --- |
| `make dev` | renders the Rauthy bootstrap (needs `jq`), then `docker compose` stack in `deploy/dev/` (Postgres+pgvector, Rauthy `0.38.3` behind the nginx branding sidecar `rauthy-branding`, partner IdP `rauthy-partner` (users `<name>@dev.localhost` from `deploy/dev/rauthy/users.json`), Mailpit, S3 via RustFS (buckets `fedifinance` + `fedifinance-archive`, provisioned by `deploy/rustfs/provision-tenant.sh`), Valkey, PDFCraft pinned `0.41.0`), waits for Rauthy and runs `deploy/rauthy/provision.sh`, `apply-branding.sh` and `apply-idp.sh` (provider `company-sso`), then `deploy/dev/init-s3.sh`; creates a PDFCraft token in `deploy/dev/.secrets/pdfcraft-token` (git-ignored) |
| `make dev-check-idp` | SSO test with Playwright (`frontend/e2e/sso.e2e.ts`): login through the partner IdP `rauthy-partner` (http://partner.localhost:8082) as provider `company-sso`, group `finance` → role `accountant`, `GET /api/v1/me`; needs `make dev`, `make run` and, once, `cd frontend && npx playwright install chromium` |
| `make dev-check-s3` | `deploy/dev/check-s3.sh`: runs `deploy/rustfs/check-archive.sh GOVERNANCE` in the RustFS container with the dev credentials (locked archive objects cannot be deleted or shortened, the data user has no access to the archive bucket); needs `make dev`, CI runs it in `frontend-e2e` |
| `make dev-check` | `curl` PDFCraft `/health` and `POST /v1/invoices` (expects a PDF) |
| `make dev-down` / `make dev-reset` | stop the stack / stop and delete volumes and token |
| `make migrate` / `make run` | apply migrations / run the API on `localhost:8080` against the dev stack (`run` sets `FEDIFINANCE_AUTH_ISSUER` to the dev Rauthy (`http://localhost:8081/auth/v1`) plus the Admin-API client of `/api/v1/users`, `FEDIFINANCE_S3_*` for the dev RustFS (user `fedifinance-data`) and `FEDIFINANCE_FEDERATION_DOMAIN=localhost:8080` with insecure HTTP and a dev `FEDIFINANCE_FEDERATION_KEY_ENCRYPTION_KEY`; `serve` requires the issuer) |
| `make openapi` | regenerate `backend/openapi.json` and `frontend/src/api/schema.d.ts` (commit both; CI checks they are current) |
| `make lint` | `cargo fmt --check`, `cargo clippy -- -D warnings`, `npm run lint` (oxlint + Prettier), `helm lint` |
| `make test` | `cargo test` (integration tests start Postgres via Testcontainers, so Docker must be running), `npm test` (Vitest) |
| `make build` | `cargo build`, `npm run build` (tsc + Vite) |
| `make fmt` | `cargo fmt`, `npm run format` |
| `cd backend && cargo deny check` | advisories, licenses (OSS only), sources; needs `cargo install cargo-deny` |

The frontend is not part of the compose stack; run it with `cd frontend && npm run dev` (Vite, http://localhost:5173, proxies `/api` to `localhost:8080`, logs in via Rauthy; see `docs/frontend.md`). E2E: with `make dev` and `make run` running, `cd frontend && npm run e2e` (login smoke + layout), `npm run screenshots` (matrix into `frontend/screenshots/`), `npm run design:drift` (copy vs. pinned PDFCraft commit); use `CI= npm run e2e` when `CI` is set locally. Frontend conventions: all UI texts go through the catalog in `src/i18n/messages.ts` (de is the source, en must be complete), amounts are decimal strings (never floats), tokens stay in memory, copied design files are changed upstream first. Dev ports (all bound to 127.0.0.1): Postgres 5432, Rauthy 8081 (`/auth/v1`), partner IdP 8082 (`partner.localhost`), Mailpit 8025, S3 9000, S3 console 9001, PDFCraft 3000; override via `deploy/dev/.env` (see `.env.example`). Credentials there are local-only defaults.

## Roadmap / TODOs (resume here)

Full list with status: `docs/roadmap.md`. Next steps:

- [ ] Review the epics in `docs/epics/` and adjust them (scope, order). PDFCraft alignment done (11/2026): E03, E07 rewritten, E00/E04/E06/E12 adjusted. Storage/platform re-aligned (12/2026): k3s + local SSDs, CloudNativePG and RustFS replicate themselves (RustFS since E23), no Ceph; E12/E13/E17/E19 adjusted, new E12-14..16.
- [ ] Run the node-platform spike (E12-14) **before buying all hardware**: the maintainer tends to power-efficient, used 1U single-socket Dell PowerEdge R350 (or R360/R340) with 8×2.5" SFF bays (native Linux, amd64), starting with three and adding more as k3s agents (scale-out, `docs/operations.md` "Wachstum"), instead of Mac minis; the spike confirms model and configuration (RAM, HBA mode, mdadm-mirrored OS, 10 GbE card, SSDs) and decides `docs/decisions.md` no. 16 (consequences for RustFS in E23 "Zielhardware").
- [x] Phase-0 GitHub issues synced with the epic files (#5, #6, #31, #32, #33, #34, #37–#40); E03-10 created as #44.
- [x] PDFCraft upstream requests R1–R11 created (maltinapro/pdfcraft#214–#224), implemented and released (PDFCraft `v0.34.0`, 11/2026; npm packages `@maltinapro/pdfcraft-design`/`@maltinapro/pdfcraft-editor` on GitHub Packages; follow-ups: maltinapro/pdfcraft#251); keep their status in `docs/pdfcraft.md` §7. PDFCraft `v0.41.0` (12/2026, VAT treatments §§ 4/13b/19 UStG, categories K/G) checked in `docs/pdfcraft.md` §1a; dev stack pinned to it, follow-ups planned in E06-05/E07-04/E07-08.
- [ ] Legal review of mandatory details on invoices/business letters by a tax/legal advisor (#45) before the first real customer.
- [x] `E00` (repository foundation: monorepo skeleton, CI, dev environment) done. Open: maintainer decision on project license (#8) and vocabulary domain (#9) in `docs/decisions.md`.
- [x] `E01` (Rust backend skeleton) done, see `docs/backend.md`.
- [x] `E02` (auth; originally with Keycloak, replaced by Rauthy in E22) done: login, roles, user management API (E02-08, UI follows with E03), outbound service auth (E02-09, callers follow with E07/E14), SSO via upstream OIDC providers tested against a second Rauthy (E02-06, E22-09); still open: a test against a real third-party IdP; see `docs/identity.md`.
- [x] `E03` (frontend skeleton) done (E03-08 Playwright E2E + screenshot matrix, E03-10 drift check); still open: switch to `@maltinapro/pdfcraft-design` (needs a `read:packages` token); tenant logo/name and notification badge in the shell done with E04-13/E04-14.
- [ ] `E04` (master data and business partners): done except E04-04 (add partner by domain, needs E05-01/03/06); company with tax profile, visibility filter (`CompanyData::shared_with`), logo/signature (S3 `data`, `branding/`), onboarding wizard, partners, articles, versioning, CSV/PDFCraft import (tested with a real PDFCraft 0.34 backup), CSV export, VAT-ID check, notifications. Remnants moved: visibility enforcement → E05-03 (public view, done)/E05-07 (partner view), notification triggers → E05-06/E06-07/E13-05, legacy documents from PDFCraft → E07-09.
- [ ] `E05` (federation, epic #95): E05-01 to E05-04 done (ADR in `docs/federation.md`; vocabulary spec `docs/vocabulary.md` with schemas in `docs/ns/v1/`, canonical URL `https://fedifinance.org/ns/v1` is a placeholder until decisions no. 9): own implementation instead of `activitypub_federation` (AGPL-3.0, `rsa` RUSTSEC-2023-0071, `chrono`, draft-cavage only), signatures per RFC 9421 with Ed25519 via `ring`, new crate `fedifinance-federation`; discovery (E05-03): one actor per instance at `{origin}/actor` built only from `CompanyData::shared_with(Audience::Public)`, WebFinger `acct:<domain>@<domain>`, NodeInfo 2.1, `FEDIFINANCE_FEDERATION_{DOMAIN,CACHE_SECS,ALLOW_INSECURE_HTTP}`, client checks that all links stay on the origin of the asked domain, no API endpoint for arbitrary domains until the SSRF protection of E05-10; key management (E05-04): one Ed25519 key per instance (`fedifinance_federation::keys`, table `federation_keys`), private key only AES-256-GCM-encrypted with `FEDIFINANCE_FEDERATION_KEY_ENCRYPTION_KEY` (required when the domain is set), `keyid` `<actor>#key-<n>`, actor has `publicKey` + `retiredKeys` (with `revoked`), rotation `POST /api/v1/federation/keys/rotate` (`federation.manage`, audited); next: E05-05 inbox/outbox.
- [ ] Decide market positioning and primary target group (`docs/decisions.md` #15, analysis in `docs/market.md`); verify the ◐-marked competitor facts before publishing. Target-group-independent consequences are already in the roadmap (new epic `E20` DATEV export/migration, E05-02, E05-11, E05-13, E12-13).
- [x] `E22` (switch from Keycloak to one Rauthy per tenant namespace, epic #159, sub-issues #160–#172) done: spike, decision, IdP-neutral token validation (roles only from the `roles` claim), Rauthy dev stack + e2e, user admin API via Rauthy API key, service auth with `resource` + client roles, frontend, login branding with logo watermark via branding proxy, SSO via upstream OIDC providers with `apply-idp.sh`, security policies as code, operations planning incl. E12-17 "Rauthy in the tenant chart", integration test `backend/crates/api/tests/rauthy.rs` against the real Rauthy image via Testcontainers as part of `make test` (its `*_IMAGE` constants must equal `deploy/dev/compose.yaml`, images are digest-pinned, Renovate updates Rauthy as one group without automerge), and E22-13 (Keycloak removed from code, config and docs; it remains only as history in `docs/decisions.md`, E00, E02 and E22). Open follow-ups: login events into the audit log (E17), test against a real third-party IdP, tenant logo on the login page (`docs/identity.md` §10).
- [x] `E23` (switch the S3 service from SeaweedFS to RustFS in dev, tests and cluster planning, epic #177, sub-issues #178–#185) done: dev stack (`deploy/dev/compose.yaml` service `s3`, `init-s3.sh`, `make dev-check-s3`), provisioning as code in `deploy/rustfs/`, backend tests via `TestS3` (Testcontainers, image pinned once in `RUSTFS_IMAGE`, kept equal to the compose tag by `infra/tests/rustfs_image.rs`), storage concept and epics rewritten for RustFS; SeaweedFS only remains as history (`git grep -i seaweed`). Every tenant namespace runs its **own RustFS cluster** (3 pods, version per tenant, archive mode on offboarding) instead of one shared cluster in namespace `storage`, so all stateful components can be updated per tenant (E23 "Topologie", storage.md S9). Open follow-ups moved to E12-04/E12-15: hardware proof on the Dell servers (real Kubernetes with NetworkPolicy, pulled SSD, hourly lifecycle rules from RustFS 1.1.0, operator/COSI re-evaluation at beta). The old dev volume can be removed with `docker volume rm fedifinance-dev_s3-data`.
- [x] ELSTER decided: direct transmission via ERiC (`docs/elster.md`, epic `E21`). Apply for the ELSTER Hersteller-ID early, it takes weeks (E21-01).
