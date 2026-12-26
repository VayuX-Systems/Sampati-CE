.PHONY: up down ps test lint evals openapi gen-api rotate-keys check-all

up:
	docker compose up --build

down:
	docker compose down

ps:
	docker compose ps

test:
	cd backend && .venv/bin/pytest --cov=sampati_ce --cov-fail-under=75

evals:
	cd backend && .venv/bin/sampati-ce run-ai-evals --eval-dir evals

lint:
	cd backend && .venv/bin/ruff check src tests alembic && .venv/bin/ruff format --check src tests alembic && .venv/bin/mypy src
	cd frontend && npm run lint && npm run typecheck

openapi:
	cd backend && .venv/bin/sampati-ce export-openapi --out ../docs/openapi.json

gen-api: openapi
	cd frontend && npm run gen:api

rotate-keys:
	cd backend && .venv/bin/sampati-ce rotate-encryption-keys

check-all: lint test evals
	cd frontend && npm run build
