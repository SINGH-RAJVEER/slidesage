# CI/CD

Pull requests into protected `main` and `dev` run Bun type, lint, and formatting checks, card/UI/web tests, edge controller and storage tests, Go integration tests against a migrated disposable PostgreSQL/Valkey pair, Go vet, application builds, workflow validation, database Compose validation, and a Wrangler dry run that builds the Container images. JSON syntax in workflow files preserves tab indentation. Keep the required `test-and-build` and `infrastructure` checks.

The API check runs `go run ./cmd/test-integration` from `apps/api`. Testcontainers uses the GitHub-hosted runner’s Docker engine to start and clean up PostgreSQL with pgvector and Valkey. The runner uses the same migration command as deployment. CI sets `GOFLAGS=-mod=readonly` for the runner, migrations, and tests so they use the checked-in module requirements.

## Frontend on Pages

Cloudflare Pages owns the `slidesage` project's Git integration. Use the repository root, build command `bun install --frozen-lockfile && bun run build:web`, and output directory `apps/web/dist`. The root `wrangler.jsonc` declares that output. Set `BUN_VERSION=1.4.5` in Pages and ensure the build image has Node.js 24 for tooling. `apps/web/.env.production` defaults `VITE_API_URL` to `https://api.slidesage.app`; a Pages environment variable overrides it. The React app's `index.html` must be in the output root. A successful empty deployment is still a broken site.

Public Pages build values are declared in root `wrangler.jsonc`, including the production AdSense publisher. Preview variables omit AdSense. Wrangler is authoritative and overrides dashboard environment variables; GitHub repository variables no longer feed frontend builds. Keep secrets out of these public build settings. Keep preview origins out of production auth/CORS allowlists unless deliberately configured with a separate backend. Pages supplies SPA fallback when there is no top-level `404.html`; public `_headers` sets `nosniff` and immutable caching for fingerprinted assets. Sources: [Wrangler configuration](https://developers.cloudflare.com/pages/functions/wrangler-configuration/), [build configuration](https://developers.cloudflare.com/pages/configuration/build-configuration/), [serving Pages](https://developers.cloudflare.com/pages/configuration/serving-pages/).

## Backend on Containers

`apps/edge/wrangler.jsonc` deploys the edge Worker at `https://api.slidesage.app`, its private R2 binding, and two Container-backed Durable Objects. The same Linux amd64 image runs separate API and continuous generation instances. Each instance connects to Neon over TLS and runs a local converter. A one-minute Cron Trigger keeps both instances available and restarts failed instances. The worker performs maintenance every 15 minutes.

`.github/workflows/deploy.yml` deploys automatically on pushes to `main`, including merged pull requests. It can also be dispatched manually on `main` after confirming `database_prepared`. It compiles the runtime, applies pending migrations with the protected `NEON_DIRECT_DATABASE_URL` secret, then uses Wrangler and Docker to publish the image and Worker. A migration failure stops deployment. The workflow checks public health and frontend CORS after publishing. Configure runtime secrets and Pages settings separately. Keep migrations compatible with the running API until the new image starts.

Migration 42 creates the tables for passkey registration and sign-in. See [Passkeys](AUTH_API.md#passkeys) for relying party and origin configuration.

Configure the `cloudflare-production` GitHub environment with secrets `CLOUDFLARE_API_TOKEN` and `NEON_DIRECT_DATABASE_URL` and variable `CLOUDFLARE_ACCOUNT_ID`. Use the direct, non-pooled Neon endpoint with `sslmode=verify-full`. Restrict it to protected `main`. The account needs Workers Paid, Containers, Durable Objects, and enabled R2. Runtime secrets are uploaded directly with Wrangler; the workflow token is never included in an application image.

```bash
bun install --frozen-lockfile
just binaries
bun run --cwd apps/edge deploy:check
# After checking schema compatibility and runtime secrets:
gh workflow run deploy.yml --ref main -f database_prepared=true
```

Local manual deployment is `just deploy-backend`, after the same prerequisites. Run Wrangler with Node.js on PATH; Bun remains the package manager. A dry run builds locally and does not publish to Cloudflare.

## Schema changes and rollback

The workflow runs Goose and River migrations while the current API and worker are still live. Keep automatic migrations backward-compatible with both. Stage incompatible changes across releases or pause application writers during a planned maintenance window. The workflow serializes releases, so coordinate any manual migrations separately. Earlier migrations can commit before a later one fails. Check the schema and use a reviewed repair or Neon point-in-time restore before retrying. For a manual migration, `infra/migrate.sh /absolute/path/to/migrate /path/to/database-url` reads the direct Neon URL from a private file. API and worker startup leave schema changes to the migrator.

A release is qualified only after public API health, cookie auth from Pages, outline and worker generation, progress streaming, image persistence after container replacement, and PPTX export pass. A green workflow alone does not prove those paths. Container updates drain the old role before starting its replacement; River jobs can resume through PostgreSQL after interruption. A rollback must use code compatible with the database schema and preserve R2 images created since cutover.
