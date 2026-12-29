# Base images are digest-pinned (resolved 2026-12-29); Dependabot's docker
# ecosystem proposes bumps. Keep the tag for readability.
FROM node:22-alpine@sha256:83d923b3c7447fd998cbada9d918d67f64efc7375a104f4ce681f0e8cd496400 AS deps
WORKDIR /app
COPY package.json package-lock.json ./
RUN npm ci --no-audit --no-fund

FROM node:22-alpine@sha256:83d923b3c7447fd998cbada9d918d67f64efc7375a104f4ce681f0e8cd496400 AS builder
WORKDIR /app
ARG NEXT_PUBLIC_API_URL=
ENV NEXT_PUBLIC_API_URL=$NEXT_PUBLIC_API_URL
COPY --from=deps /app/node_modules ./node_modules
COPY . .
RUN npm run build

FROM node:22-alpine@sha256:83d923b3c7447fd998cbada9d918d67f64efc7375a104f4ce681f0e8cd496400 AS runtime
WORKDIR /app
ENV NODE_ENV=production \
    PORT=3000 \
    HOSTNAME=0.0.0.0 \
    SAMPATI_INTERNAL_API_URL=http://core:8000

RUN addgroup -S -g 1001 sampati && adduser -S -u 1001 -G sampati sampati

COPY --from=builder --chown=sampati:sampati /app/.next/standalone ./
COPY --from=builder --chown=sampati:sampati /app/.next/static ./.next/static

USER sampati
EXPOSE 3000

CMD ["node", "server.js"]
