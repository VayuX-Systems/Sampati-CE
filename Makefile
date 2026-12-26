.PHONY: help check-all backend-lint backend-test ai-evals gen-api frontend-lint frontend-build up down

help:
	@echo "Sampati Community Edition (Rust + JS/TS) targets:"
	@echo "  make check-all      Run backend clippy/tests/evals + OpenAPI + frontend checks"
	@echo "  make backend-lint   Run cargo fmt --check and cargo clippy -D warnings"
	@echo "  make backend-test   Run Rust unit and integration tests"
	@echo "  make ai-evals       Run synthetic PII redaction and mapping retrieval evals"
	@echo "  make gen-api        Export OpenAPI spec and regenerate frontend types"
	@echo "  make frontend-lint  Run ESLint and tsc typecheck"
	@echo "  make frontend-build Build production Next.js bundle"
	@echo "  make up / down      Start or stop Docker Compose services"

backend-lint:
	cd backend && cargo fmt --check && cargo clippy --all-targets -- -D warnings

backend-test:
	cd backend && cargo test

ai-evals:
	cd backend && cargo run --bin sampati-ce -- run-ai-evals --evals-dir evals --plugins-dir ../../sampati-sdk/examples

gen-api:
	cd backend && cargo run --bin sampati-ce -- export-openapi --out ../docs/openapi.json
	cd frontend && npm run gen:api

frontend-lint:
	cd frontend && npm run lint && npm run typecheck

frontend-build:
	cd frontend && npm run build

check-all: backend-lint backend-test ai-evals gen-api frontend-lint frontend-build

up:
	docker compose up --build -d

down:
	docker compose down
