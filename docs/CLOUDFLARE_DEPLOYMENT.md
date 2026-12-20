# Cloudflare deployment

## Fresh production deployment on 2026-11-03

The API custom domain now routes to the `slidesage-backend` Worker and its Cloudflare Containers. A fresh Neon database was migrated through Goose version 41 and the River migrations; no existing database or images were imported. The private R2 bucket is `slidesage-objects` in Asia-Pacific. The API and generation instances were observed running, the one-minute Worker schedule was configured, and `/health` returned HTTP 200. A production R2 gateway test verified authenticated writes, byte-for-byte reads, deletion, and rejection of unauthenticated reads. A fingerprinted Pages asset returned a Cloudflare cache hit. The application database read cache remains disabled in the Containers configuration.

The user verified GitHub OAuth sign-in and generated a basic two-slide presentation. Image upload through the application, export, scheduled restart behavior, and restore remain to be verified.

- [ ] Investigate and fix Google OAuth sign-in in production, then verify the complete sign-in flow.

The image was built locally and pushed to the Cloudflare registry using Podman. Podman's locally reported repository digest differed from the digest of the pushed manifest, so Wrangler's initial Dockerfile deployment failed image preparation. The successful deployment used the actual digest written by `podman push --digestfile` as a digest-pinned named image in a temporary Wrangler configuration. Keep the referenced image in the registry; deleting it breaks redeployment of this release. Future deployments must verify the remote manifest digest or use a compatible Docker build and push workflow.

[Research notes](CLOUDFLARE_RESEARCH.md) record the platform constraints.

## Prerequisites

- Workers Paid, Containers, Durable Objects, and enabled R2 on the same Cloudflare account.
- A token that can manage the Worker, Container images, Durable Objects, R2, and the custom API domain. Keep it outside version control as `CLOUDFLARE_API_TOKEN`; set `CLOUDFLARE_ACCOUNT_ID` separately.
- Docker-compatible local builds, Node.js 24, Bun, and the repository's Go toolchain. Wrangler runs under Node.js; use Bun to install and invoke it.
- Auth and rate-limit secrets, every active and retired BYOK encryption key, and provider and payment credentials.
- A Neon project with a `neondb` database in Singapore on PostgreSQL 18. Keep its connection URL in a mode `600` file outside the repository, never in Wrangler vars, docs, or command lines. The runtime uses the `-pooler` host; migrations use the direct host without `-pooler`.

## Build and prepare secrets

```bash
bun install --frozen-lockfile
just binaries
bun check
bun run --cwd apps/edge test
bun run --cwd apps/edge deploy:check
```

Export the runtime environment as a JSON array of `NAME=value` strings into a private file outside the repository. Create the Worker secret payload without printing credentials:

```bash
bun infra/cloudflare/prepare-secrets.ts /private/api-env.json /private/neon-pooler-url
bunx wrangler secret bulk infra/cloudflare/secrets.json --config apps/edge/wrangler.jsonc
```

The helper preserves the runtime's auth, billing, provider, and versioned BYOK settings, replaces only the database URL with the Neon file, which must set `sslmode=require` or stricter, and selects `openrouter/free`. It refuses to overwrite its output. Review variable names and source provenance without publishing secret values. `APP_ENV` and `OBJECT_STORAGE_TOKEN` are Worker secrets. The Cloudflare API token is never forwarded to a Container. Keep generated secret files with mode `600` and remove the temporary environment export after verification.

## Rotate OAuth credentials

Google credentials live in `APP_ENV`, a write-only secret, unless they are also set as dedicated Worker secrets. Set both as their own secrets and the controller merges them over `APP_ENV` for both Containers, so a rotation never rewrites the application environment:

```bash
bunx wrangler secret put GOOGLE_CLIENT_ID --config apps/edge/wrangler.jsonc
bunx wrangler secret put GOOGLE_CLIENT_SECRET --config apps/edge/wrangler.jsonc
```

Each command creates a Worker version and the controller replaces both Containers with the new values. The OAuth client must list `https://api.slidesage.app/auth/callback/google` as an authorized redirect URI; a missing entry makes Google reject sign-in with `redirect_uri_mismatch`. Delete both secrets to fall back to the values inside `APP_ENV`.

## Migrations and recovery

The release workflow applies migrations; see [Schema changes and rollback](CI_CD.md#schema-changes-and-rollback). To run one manually, compile `dist/migrate` with `just binaries`, create a Neon restore branch, pause application writers before incompatible schema changes, then run:

```bash
infra/migrate.sh "$PWD/dist/migrate" /private/neon-direct-url
```

The script reads the URL from a private file, refuses the `-pooler` host, and passes the URL to the binary through the environment without printing it.

To recover Neon, pause both Cloudflare application instances, restore a point-in-time branch in the Neon console, and point the `DATABASE_URL` in `APP_ENV` at it, or reset the primary branch to that point. Keep writers stopped until the database and matching application version are verified. An application rollback does not reverse schema migrations.

## Runtime checks

The backend Worker deployment also publishes the route `www.slidesage.app/*`. Keep the `www` DNS record proxied. The deploy token needs Workers Routes edit access to the `slidesage.app` zone, and any conflicting Worker route must be resolved in that zone. The Worker returns HTTP 308 at the edge, preserving the path and query on `https://slidesage.app` without contacting the current `www` origin or starting a Container. After deployment, `curl -sS -D - -o /dev/null 'https://www.slidesage.app/sign-in?next=%2Fprofile'` should return 308 and `Location: https://slidesage.app/sign-in?next=%2Fprofile`. [Cloudflare Workers routes](https://developers.cloudflare.com/workers/configuration/routing/routes/)

- `https://api.slidesage.app/health` responds through the edge Worker, and the one-minute heartbeat starts both fixed instances without a browser request.
- Sign-in from Pages sets the existing secure API cookie. Auth callbacks, CORS, account balances, and BYOK credentials still work.
- A real outline request uses `openrouter/free`. A generation job runs in the Cloudflare worker, and progress reconnects correctly over SSE.
- A generated or uploaded image is readable through its authorized API route. It remains readable after replacing both Containers. Direct unauthorized gateway reads, writes, and deletes fail.
- Export a deck with images to PPTX, then verify maintenance can delete images for a deleted presentation.
- A Container started with a database URL that lacks `sslmode=require` or overrides its host refuses to start. Neon point-in-time restore to a branch works, and the restored branch accepts a migration run.
- Verify backup and restore procedures and schema compatibility before calling a rollback safe.

## Email delivery

OTP email goes through Cloudflare Email Service. Containers post each message to the Worker's `/__email` route, which checks `EMAIL_GATEWAY_TOKEN` and sends through the `EMAIL` `send_email` binding. The Worker sets the sender from `EMAIL_FROM_ADDRESS` and `EMAIL_FROM_NAME` in `apps/edge/wrangler.jsonc`, and the binding's `allowed_sender_addresses` must list the same address. Each request carries one recipient.

To switch production from Resend:

1. Onboard `slidesage.app` for sending under Email Service in the Cloudflare dashboard and let it add the DNS records. Until then, sends fail with `E_SENDER_DOMAIN_NOT_CONFIGURED`.
2. Deploy the Worker. Without the secret, the gateway answers `404` and Containers keep using the Resend settings in `APP_ENV`.
3. Store a random token as a Worker secret:

```sh
openssl rand -hex 32 | bunx wrangler secret put EMAIL_GATEWAY_TOKEN --config apps/edge/wrangler.jsonc
```

The secret creates a new Worker version, and the controller replaces both Containers with the gateway settings. To roll back, delete the secret; Containers return to Resend if `RESEND_API_KEY` is still in `APP_ENV`. Workers Paid includes a monthly sending allowance; see [Email Service pricing](https://developers.cloudflare.com/email-service/platform/pricing/).

## Lifecycle and operational limits

The two Durable Object names are fixed; request paths cannot allocate additional instances or address the private worker. Containers run on demand. API requests start the API and renew its five-minute inactivity timeout. Non-read requests also start the worker, which exits on its own once the generation queue has had no running or due work for `WORKER_IDLE_EXIT`; an exit within a minute of a wake restarts it, so a job enqueued during shutdown is not stranded. A five-minute Cron renews the worker's fifteen-minute backstop timeout only while it runs, or replaces it if it is still on an earlier release, and a six-hourly Cron starts it for maintenance. After a Durable Object restart, its constructor restores timeout and monitoring. Startup probes readiness before proxying. On an image or Worker version change, the controller signals the old supervisor and allows up to 60 seconds to drain before replacement.

The supervisor keeps the converter alive while Go drains in-flight work, and exits when a dependency fails. River's durable PostgreSQL queue supplies recovery after interruption. The generation process runs maintenance on start and every 15 minutes while up. River polls PostgreSQL only while the worker runs, so Neon compute can scale to zero between bursts of use. Platform interruptions and missed heartbeats can still stop an instance, so real restart tests remain a production gate. Source: [Container lifecycle](https://developers.cloudflare.com/containers/concepts/architecture/).
