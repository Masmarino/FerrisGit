# Every base image is pinned by digest: a tag can be pushed again with something else in it. Dependabot moves both.
FROM --platform=$BUILDPLATFORM node:26.15.1-alpine3.25@sha256:5f34ae846dc28d3666d2929d94301a3cf79ca946c36f467525ee869dfb171e33 AS frontend-build

WORKDIR /app/frontend

COPY frontend/package*.json ./

RUN npm ci

COPY frontend/ ./
# frontend/docs is a symlink to docs/, so the documentation pages end up in the app as static assets.
COPY docs/ ../docs/

RUN npm run build -- --configuration production

FROM rust:1.101.0-alpine3.25@sha256:8d4d01b8a90fa378730b35ca7a07c6dae02c95a3b4ca5e4905807206f26ae997 AS backend-build

WORKDIR /app

RUN apk add --no-cache pkgconfig build-base git

COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY .sqlx ./.sqlx
COPY crates ./crates
COPY migrations ./migrations

ENV SQLX_OFFLINE=true

RUN cargo build --release -p ferrisgit-api --locked

FROM alpine:3.25@sha256:deacde40308b959536d03736c06b3d40e090189155a25fe244ec5c606cf9dc2e AS runtime

WORKDIR /app

# git http-backend comes from alpine's git-daemon package.
RUN apk upgrade --no-cache && apk add --no-cache git git-daemon ca-certificates

COPY --from=backend-build /app/target/release/ferrisgit-api ./ferrisgit-api
COPY --from=frontend-build /app/frontend/dist/ferrisgit-web/browser ./static

ENV STATIC_DIR=/app/static

EXPOSE 8080

RUN addgroup -S ferrisgit && adduser -S -G ferrisgit -h /app -H ferrisgit \
    && mkdir -p /data \
    && chown -R ferrisgit:ferrisgit /app /data

USER ferrisgit

CMD ["./ferrisgit-api"]
