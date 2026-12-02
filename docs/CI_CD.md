# CI/CD

Pull requests into protected `main` and `dev` run application type checks, card/UI/web tests, edge controller and storage tests, Go integration tests against a migrated disposable PostgreSQL/Valkey pair, Go vet, application builds, workflow validation, database Compose validation, and a Wrangler dry run that builds the Container images. JSON syntax in workflow files preserves tab indentation. Keep the required `test-and-build` and `infrastructure` checks.

## Frontend on Pages

Cloudflare Pages owns the `slidesage` project's Git integration. Use the repository root, build command `bun install --frozen-lockfile && bun run build:web`, and output directory `apps/web/dist`. The root `wrangler.jsonc` declares that output. Set `BUN_VERSION=1.4.4` in Pages and ensure the build image has Node.js 24 for tooling. `apps/web/.env.production` defaults `VITE_API_URL` to `https://api.slidesage.app`; a Pages environment variable overrides it. The React app's `index.html` must be in the output root. A successful empty deployment is still a broken site.

Public Pages build values are declared in root `wrangler.jsonc`, including the production AdSense publisher. Preview variables omit AdSense. Wrangler is authoritative and overrides dashboard environment variables; GitHub repository variables no longer feed frontend builds. Keep secrets out of these public build settings. Keep preview origins out of production auth/CORS allowlists unless deliberately configured with a separate backend. Pages supplies SPA fallback when there is no top-level `404.html`; public `_headers` sets `nosniff` and immutable caching for fingerprinted assets. Sources: [Wrangler configuration](https://developers.cloudflare.com/pages/functions/wrangler-configuration/), [build configuration](https://developers.cloudflare.com/pages/configuration/build-configuration/), [serving Pages](https://developers.cloudflare.com/pages/configuration/serving-pages/).

## Backend on Containers

`apps/edge/wrangler.jsonc` deploys the edge Worker at `https://api.slidesage.app`, its private R2 binding, and two Container-backed Durable Objects. The same Linux amd64 image runs separate API and continuous generation instances. Each instance connects to Neon over TLS and runs a local converter. A one-minute Cron Trigger keeps both instances available and restarts failed instances. The worker performs maintenance every 15 minutes.

`.github/workflows/deploy.yml` deploys automatically on pushes to `main`, including merged pull requests. It can also be dispatched manually on `main` after confirming `database_prepared`. It compiles the runtime, then uses Wrangler and Docker to build and publish the image and Worker, and checks public health and frontend CORS. The workflow does not migrate the database, upload runtime secrets, or change Pages settings. Confirm schema compatibility and runtime secrets before merging; production deployment follows the merge automatically. There is no push-to-VPS deployment or frontend container build.

Apply migration 42 before deploying passkey support. It adds the tables used for passkey registration and sign-in. See [Passkeys](AUTH_API.md#passkeys) for relying party and origin configuration.

Configure the `cloudflare-production` GitHub environment with secret `CLOUDFLARE_API_TOKEN` and variable `CLOUDFLARE_ACCOUNT_ID`. Restrict it to protected `main`. The account needs Workers Paid, Containers, Durable Objects, and enabled R2. Runtime secrets are uploaded directly with Wrangler; the workflow token is never included in an application image.

```bash
bun install --frozen-lockfile
just binaries
bun run --cwd apps/edge check
# After checking schema compatibility and runtime secrets:
gh workflow run deploy.yml --ref main -f database_prepared=true
```

Local manual deployment is `just deploy-backend`, after the same prerequisites. Run Wrangler with Node.js on PATH; Bun remains the package manager. A dry run builds locally and does not publish to Cloudflare.

## Schema changes and rollback

Database migrations remain an explicit operation against Neon. `infra/migrate.sh /absolute/path/to/migrate /path/to/database-url` reads the direct-host URL from a private file and runs the compiled migration binary; create a Neon restore branch first. Apply backward-compatible schema changes before merging code that requires them. Incompatible changes require a planned maintenance window with application writers stopped before the migration and merge. Automatic Container startup never races to migrate the schema.

A release is qualified only after public API health, cookie auth from Pages, outline and worker generation, progress streaming, image persistence after container replacement, and PPTX export pass. A green workflow alone does not prove those paths. Container updates drain the old role before starting its replacement; River jobs can resume through PostgreSQL after interruption. A rollback must use code compatible with the database schema and preserve R2 images created since cutover.
