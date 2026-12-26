# Self-contained Community Edition backend image.
# Installs `sampati-sdk` from SAMPATI_SDK_SPEC (defaults to VayuX-Systems/sampati-sdk @ main;
# override with "sampati-sdk>=0.1.0,<0.2.0" once published to PyPI, or a local wheel path).
#
# Production default: zero fixture/demo plugins are installed.
# To install contract-test reference fixtures in a dev/CI image only, pass:
#   --build-arg INSTALL_REFERENCE_PLUGINS=true
FROM python:3.12-slim-bookworm AS builder

ARG SAMPATI_SDK_SPEC="git+https://github.com/VayuX-Systems/sampati-sdk.git@main"
ARG SAMPATI_REF_PLATFORM_SPEC="git+https://github.com/VayuX-Systems/sampati-sdk.git@main#subdirectory=examples/reference-platform"
ARG SAMPATI_REF_COMPLIANCE_SPEC="git+https://github.com/VayuX-Systems/sampati-sdk.git@main#subdirectory=examples/reference-compliance"
ARG INSTALL_REFERENCE_PLUGINS=false

ENV PIP_NO_CACHE_DIR=1 \
    PYTHONDONTWRITEBYTECODE=1 \
    PYTHONUNBUFFERED=1

RUN apt-get update \
 && apt-get install -y --no-install-recommends git ca-certificates \
 && rm -rf /var/lib/apt/lists/*

WORKDIR /build

COPY backend /build/backend

RUN pip install --upgrade pip \
 && pip install --prefix=/install \
      "${SAMPATI_SDK_SPEC}" \
      /build/backend \
 && if [ "$INSTALL_REFERENCE_PLUGINS" = "true" ]; then \
      pip install --prefix=/install \
        "${SAMPATI_REF_PLATFORM_SPEC}" \
        "${SAMPATI_REF_COMPLIANCE_SPEC}"; \
    fi

FROM python:3.12-slim-bookworm AS runtime

ENV PYTHONDONTWRITEBYTECODE=1 \
    PYTHONUNBUFFERED=1

RUN groupadd --system --gid 1001 sampati \
 && useradd --system --uid 1001 --gid sampati --home /app --shell /usr/sbin/nologin sampati \
 && mkdir -p /data/evidence_blobs \
 && chown -R sampati:sampati /data/evidence_blobs

WORKDIR /app
COPY --from=builder /install /usr/local
COPY backend/alembic.ini /app/alembic.ini
COPY backend/alembic /app/alembic

USER sampati
EXPOSE 8000

HEALTHCHECK --interval=30s --timeout=5s --start-period=15s --retries=3 \
  CMD python -c "import urllib.request; urllib.request.urlopen('http://127.0.0.1:8000/healthz')"

CMD ["uvicorn", "sampati_ce.api.app:app", "--host", "0.0.0.0", "--port", "8000"]
