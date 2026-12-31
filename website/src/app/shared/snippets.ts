// Code shown on the site. Same in every language: commands and YAML aren't translated.

/**
 * From the CI/CD examples of the docs (docs/ci-cd/exemples.md), minus the optional `cache` and `variables` keys:
 * a complete file FerrisGit accepts, short enough to read next to the pipeline it draws.
 */
export const CI_EXAMPLE = `stages: [lint, test]

jobs:
  format:
    stage: lint
    image: rust:1
    script:
      - rustup component add rustfmt
      - cargo fmt --all -- --check

  clippy:
    stage: lint
    image: rust:1
    script:
      - rustup component add clippy
      - cargo clippy --all-targets -- -D warnings

  test:
    stage: test
    image: rust:1
    needs: [format, clippy]
    script:
      - cargo test --all-targets
`

/** The hero's one-liner: the command that starts the stack (docs/administration/installation.md). */
export const HERO_COMMAND = 'docker compose up -d --build'

/**
 * What the hero prints: the command that measures the stack and its output, copied as printed. The figures and the
 * way they were taken are in docs/administration/ressources.md.
 */
export const PROOF_TERMINAL = `$ docker stats --no-stream measure-ferrisgit-server-1 measure-postgres-1
CONTAINER ID   NAME                         CPU %     MEM USAGE / LIMIT     MEM %     NET I/O         BLOCK I/O         PIDS
3affdfb3a93f   measure-ferrisgit-server-1   0.00%     6.105MiB / 15.62GiB   0.04%     22kB / 18.6kB   0B / 0B           17
75b685b52322   measure-postgres-1           0.02%     85.98MiB / 15.62GiB   0.54%     413kB / 347kB   63.2MB / 60.8MB   16`

/** From docs/administration/installation.md. */
export const COMPOSE_COMMANDS = `git clone https://github.com/Masmarino/FerrisGit.git
cd FerrisGit
cp .env.example .env
# set POSTGRES_PASSWORD, JWT_SECRET, SETTINGS_ENCRYPTION_KEY and the admin password in .env
docker compose up -d --build
`

/** From docs/administration/deploiement-kubernetes.md. */
export const HELM_COMMANDS = `git clone https://github.com/Masmarino/FerrisGit.git
cd FerrisGit
helm upgrade --install ferrisgit ./helm/ferrisgit \\
  --namespace ferrisgit --create-namespace \\
  --set image.tag=0.2.2 \\
  --set ingress.host=git.example.com \\
  --set-string ferrisgit.trustedProxyCidrs=10.42.0.0/16
kubectl -n ferrisgit rollout status deployment/ferrisgit
`

const SCRIPTS_URL = 'https://raw.githubusercontent.com/Masmarino/FerrisGit/main/scripts'

/** The ways to install fgit, from docs/ligne-de-commande/presentation.md. The texts are under install.cli.<id>. */
export const FGIT_COMMANDS = [
  { id: 'brew', code: 'brew install masmarino/tap/fgit' },
  { id: 'script', code: `curl -fsSL ${SCRIPTS_URL}/install-fgit.sh | sh` },
  { id: 'windows', code: `irm ${SCRIPTS_URL}/install-fgit.ps1 | iex` },
] as const

/** From the Development section of the README: the backend with cargo, the web application with the Angular CLI. */
export const SOURCE_COMMANDS = `git clone https://github.com/Masmarino/FerrisGit.git
cd FerrisGit
cp .env.example .env          # then set real secrets
./scripts/dev.sh              # PostgreSQL via Compose, cargo run on :8080, ng serve on :4201
`

/**
 * The response of a local instance (version 0.2.0) to the command, copied as printed. The four security headers come from
 * security_headers() in crates/ferrisgit-api/src/lib.rs, which sets them on every response; x-robots-tag comes from the
 * public pages setting.
 */
export const SECURITY_HEADERS = `$ curl -s -D - -o /dev/null http://localhost:8080/health
HTTP/1.1 200 OK
content-type: text/plain; charset=utf-8
content-security-policy: default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'
x-frame-options: DENY
x-content-type-options: nosniff
referrer-policy: no-referrer
x-robots-tag: noindex, nofollow
content-length: 2
date: Thu, 31 Dec 2026 10:06:50 GMT`
