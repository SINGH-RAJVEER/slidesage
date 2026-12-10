# Environment variables

- Copy `.env.example` to `.env`; devenv loads it for API, worker, and Bun processes.
- Keep `.env` out of version control. Keep database credentials in the retained VPS `.env`. Store application settings in the Cloudflare Worker `APP_ENV` secret. The Container controller supplies its public origins, converter address, object gateway, and SSH configuration. See [Cloudflare deployment](CLOUDFLARE_DEPLOYMENT.md).

## Core

| Variable | Required | Default | Purpose |
| --- | --- | --- | --- |
| `AUTH_SECRET` | Production | Local-only development secret | Signs JWTs; HTTPS deployments require at least 32 characters |
| `BASE_URL` | No | `http://localhost:8000` | Public API and auth callback origin |
| `PORT` | No | `8000` | API listen port |
| `HOST` | No | `0.0.0.0` | API listen host |
| `DATABASE_URL` | No locally | Local devenv database | PostgreSQL connection string |
| `DATABASE_CONNECT_TIMEOUT` | No | `10` | PostgreSQL connection timeout in seconds |
| `DATABASE_IDLE_TIMEOUT` | No | `20` | PostgreSQL idle connection timeout in seconds |
| `DATABASE_POOL_MAX` | No | `5` | Maximum open and idle connections in the Go API pool |
| `RATE_LIMIT_HASH_SECRET` | Production | `AUTH_SECRET` | Independent secret mixed into hashed rate-limit identities |
| `TRUST_PROXY_HEADERS` | No | `false` | Allows Go to use proxy-supplied client-IP headers; enable only behind a proxy that replaces them |
| `CORS_ORIGINS` | No | Local frontend origins, `https://slidesage.app`, and `https://www.slidesage.app` | Comma-separated allowed web origins; trailing slashes are normalized |
| `CORS_ORIGIN` | No | Default CORS origins | Single-origin fallback; trailing slashes are normalized |
| `BETTER_AUTH_TRUSTED_ORIGINS` | No | `CORS_ORIGINS`, else the local frontend origins | Comma-separated auth callback origins; trailing slashes are normalized |
| `WEBAUTHN_RP_ID` | No | First WebAuthn origin host that is not an IP address | Stable frontend domain for passkeys. Use `slidesage.app` in production and `localhost` in local development |
| `WEBAUTHN_RP_ORIGINS` | No | `BETTER_AUTH_TRUSTED_ORIGINS` | Comma-separated frontend origins with scheme and optional port, without a path or trailing slash. Include them in `CORS_ORIGINS` when the API is on a separate origin |
| `WEBAUTHN_PREFER_ML_DSA` | No | `false` | Set to `true` to offer ML-DSA first when registering new passkeys. All classical algorithms remain available in their usual order. On Cloudflare, set the string `"true"` in `APP_ENV` |
| `VITE_API_URL` | No | `http://localhost:8000` | Browser API origin without a path suffix; set production to `https://api.slidesage.app` |
| `NODE_ENV` | No | `development` in devenv | Controls production auth and email-delivery safeguards; OTP values are never logged |

- Devenv supplies local PostgreSQL credentials, defaulting to `slidesage`, and port `5432`. Use active `PGPORT` when devenv selects another port.
- Managed API and migration commands build `DATABASE_URL` from active `PGPORT` rather than reloading a stale `.env` value.
- The API uses one bounded `database/sql` pool.
- Production web builds ignore loopback `VITE_API_URL` values and fall back to same-origin routes.

| Variable | Required | Default | Purpose |
| --- | --- | --- | --- |
| `GENERATION_STREAM_LIMIT` | No | `40` | Maximum concurrent generation SSE streams in one API process |
| `GENERATION_STREAM_LIMIT_PER_USER` | No | `3` | Maximum concurrent generation SSE streams for one user in one API process |

- Use an independent production `RATE_LIMIT_HASH_SECRET` so auth-secret rotation does not reset identity hashes. See [Rate limiting](RATE_LIMITING.md).

## Ads

| Variable | Required | Default | Purpose |
| --- | --- | --- | --- |
| `VITE_ADSENSE_CLIENT_ID` | No | Unset, no ads | AdSense publisher ID (`ca-pub-...`) for the web build |
| `VITE_ADSENSE_SLOT_MARKETPLACE` | No | Unset | Ad unit ID for `/marketplace` |

- Production sets these as Cloudflare Pages build environment variables. See [Ads](ADS.md).

## Database read cache

| Variable | Required | Default | Purpose |
| --- | --- | --- | --- |
| `CACHE_VALKEY_ADDR` | No | Empty | Valkey host:port; empty disables caching |
| `CACHE_VALKEY_AUTH` | Production cache | Empty | `password` sends `CACHE_VALKEY_PASSWORD`; empty skips AUTH in local development |
| `CACHE_VALKEY_PASSWORD` | With `password` auth | Empty | Valkey `requirepass` value for a self-hosted server |
| `CACHE_VALKEY_CA_PEM` | With TLS | Empty | Trusted TLS CA certificates |
| `CACHE_TIMEOUT_MS` | No | `100` | Operation timeout, 1 to 1,000 milliseconds |

- The first Containers cutover disables the optional Valkey cache; reads go directly to PostgreSQL.
- See [Database cache](DATABASE_CACHE.md) for read paths, invalidation, fallback, and production setup.

## Generation worker

| Variable | Required | Default | Purpose |
| --- | --- | --- | --- |
| `WORKER_CONCURRENCY` | No | `2` | Maximum concurrent River generation jobs in one worker process |
| `WORKER_DATABASE_POOL_MAX` | No | `WORKER_CONCURRENCY + 3` | Maximum open and idle connections in the worker database pool |
| `WORKER_DRAIN_TIMEOUT` | No | `8` | Graceful shutdown timeout in seconds after `SIGINT` or `SIGTERM` |
| `WORKER_HEALTH_PORT` | No | `8080` | Worker `/live`, `/ready`, health server port |
| `WORKER_MAINTENANCE_INTERVAL` | No | Disabled locally | Duration of at least one minute; Containers sets `15m` for recovery and image/account cleanup, which also runs on start |
| `WORKER_IDLE_EXIT` | No | Disabled | Duration of at least one minute; the worker exits cleanly after the generation queue stays idle this long. Containers sets `5m` |

- Worker needs the same database, provider, and BYOK encryption settings as API.
- Health probes and shutdown are in [Worker operation](GENERATION_WORKER.md#process-configuration).


## AI and research

| Variable | Required | Default | Purpose |
| --- | --- | --- | --- |
| `OPEN_ROUTER_API_KEY` | Yes for default generation | None | Server OpenRouter authentication; BYOK replaces only generation calls |
| `OPEN_ROUTER_MODEL` | No | `openrouter/free` | Server-owned OpenRouter generation model |
| `OPEN_ROUTER_API_BASE` | No | OpenRouter chat completions endpoint | Chat endpoint override |
| `PROVIDER_VALIDATION_TIMEOUT_MS` | No | `15000` | Total timeout for listing models from a user-connected BYOK provider |
| `EXA_API_KEY` | For web research | None | Exa search authentication |
| `EXA_REQUEST_TIMEOUT_MS` | No | `10000` | Maximum Exa request duration; caller cancellation can stop it earlier |

- OpenRouter funds default generation; valid BYOK selection replaces those calls. Research always uses Exa.
- `OPEN_ROUTER_MODEL` overrides the server default. Free models still have availability and rate limits.

## Authentication and email

| Variable | Required | Default | Purpose |
| --- | --- | --- | --- |
| `EMAIL_GATEWAY_URL` | Production email | None | Edge Worker email route, `https://api.slidesage.app/__email`. The Worker passes it to Containers only when `EMAIL_GATEWAY_TOKEN` is set |
| `EMAIL_GATEWAY_TOKEN` | Production email | None | Worker secret of at least 32 characters that authorizes Containers to send through Cloudflare Email Service |
| `RESEND_API_KEY` | Fallback email | None | Sends OTPs through Resend when the gateway settings are absent, such as in local development |
| `RESEND_FROM_EMAIL` | No | `onboarding@resend.dev` | Sender address on a Resend-verified domain; prefer plain `email@example.com` syntax because some dotenv loaders preserve quotes |
| `EMAIL_DELIVERY_TIMEOUT_MS` | No | `10000` | Maximum wait for the provider to accept an OTP email |
| `GOOGLE_CLIENT_ID` | For Google OAuth | None | Google OAuth client ID; a dedicated Worker secret overrides the `APP_ENV` value |
| `GOOGLE_CLIENT_SECRET` | For Google OAuth | None | Google OAuth client secret; a dedicated Worker secret overrides the `APP_ENV` value |
| `GITHUB_CLIENT_ID` | For GitHub OAuth | None | GitHub OAuth client ID |
| `GITHUB_CLIENT_SECRET` | For GitHub OAuth | None | GitHub OAuth client secret |

- The API sends through Cloudflare Email Service when both gateway settings are present, and otherwise through Resend. The Worker sets the sender from its `EMAIL_FROM_ADDRESS` and `EMAIL_FROM_NAME` vars, so `RESEND_FROM_EMAIL` does not apply to Cloudflare delivery.
- Without either provider configured, OTP requests return `503`, in development too; OTPs are never logged. Configure Resend locally to receive codes.
- OAuth callbacks use `${BASE_URL}/auth/callback/google` and `${BASE_URL}/auth/callback/github`. Register the production callback (`https://api.slidesage.app/auth/callback/google`) as an authorized redirect URI on the OAuth client.
- Prefer dedicated `GOOGLE_CLIENT_ID` and `GOOGLE_CLIENT_SECRET` Worker secrets. The controller merges them over `APP_ENV`, so rotating Google credentials never requires rebuilding the application environment. When either secret is absent, the `APP_ENV` values apply.
- The Container controller sets `BASE_URL=https://api.slidesage.app` explicitly.
- See [Authentication](AUTH_API.md) for cookie and email behavior.

## Billing

| Variable | Required | Default | Purpose |
| --- | --- | --- | --- |
| `RAZORPAY_KEY_ID` | Yes | None | Public checkout key |
| `RAZORPAY_KEY_SECRET` | Yes | None | Creates orders and verifies payments |
| `RAZORPAY_WEBHOOK_SECRET` | Yes | None | Verifies signatures against the exact raw Razorpay webhook body |
| `RAZORPAY_REQUEST_TIMEOUT_MS` | No | `15000` | Maximum Razorpay API request duration |

- API startup requires all three Razorpay credentials. Local `.env.example` includes placeholders.

## Ad rewards

| Variable | Required | Default | Purpose |
| --- | --- | --- | --- |
| `AD_REWARDS_ENABLED` | No | `false` | Offers rewarded ads for points |
| `AD_REWARD_GPT_AD_UNIT` | When enabled | None | Google Ad Manager rewarded ad unit path served to the web client |
| `AD_REWARD_POINTS_PER_VIEW` | No | `5` | Points credited per completed view |
| `AD_REWARD_DAILY_VIEWS` | No | `5` | Credited views per user per UTC day |
| `AD_REWARD_MONTHLY_POINTS` | No | `60` | Ad points per user per UTC month |
| `AD_REWARD_MIN_WATCH_SECONDS` | No | `15` | Shortest accepted time from session to claim |
| `AD_REWARD_COOLDOWN_SECONDS` | No | `60` | Wait after a credited view before the next session |
| `AD_REWARD_SESSION_TTL_SECONDS` | No | `600` | How long a session stays claimable |
| `AD_REWARD_MIN_ACCOUNT_AGE_HOURS` | No | `24` | Account age before a user can earn |

- Ad rewards stay off unless `AD_REWARDS_ENABLED=true` and an ad unit is set. A zero reward or cap, or a TTL not longer than the minimum watch time, also turns them off.
- The reasoning behind the defaults is in [Ad rewards](AD_REWARDS.md#economics).

## Card documents and image storage

| Variable | Required | Secret | Purpose |
| --- | --- | --- | --- |
| `PRESENTATION_STORAGE_DIR` | Stored images | No | Local image directory, created on first use. Devenv uses `.devenv/state/objects`; leave empty in Containers. |
| `OBJECT_STORAGE_URL` | Container images | No | Authenticated edge gateway URL, `https://api.slidesage.app/__storage`; mutually exclusive with `PRESENTATION_STORAGE_DIR` |
| `OBJECT_STORAGE_TOKEN` | Remote images | Yes | Shared token of at least 32 characters; stored as a Worker secret and passed to Containers |
| `CARD_CONVERTER_URL` | Card generation | No | Base URL of the card converter the worker calls; devenv sets `http://127.0.0.1:8090`. Without it the API refuses generation |
| `CARD_CONVERTER_HOST` | No | No | Converter listen address; defaults to `127.0.0.1` so the service stays private |
| `CARD_CONVERTER_PORT` | No | No | Converter listen port; falls back to `PORT`, then `8090` |
| `UNSPLASH_ACCESS_KEY` | Stock photos | Yes | Unsplash key; without it stock routes return `503` and generation uses text layouts. Uploads remain available |
| `UNSPLASH_API_BASE` | No | No | Unsplash API base URL; defaults to `https://api.unsplash.com`. Only for tests and local stubs |

- Production enables photos when `UNSPLASH_ACCESS_KEY` is set in the Worker `APP_ENV` secret, and disables them when it is empty.

## Observability

| Variable | Required | Default | Purpose |
| --- | --- | --- | --- |
| `OTEL_EXPORTER_OTLP_ENDPOINT` | No | Empty | Common OTLP endpoint; telemetry export stays disabled while empty |
| `OTEL_EXPORTER_OTLP_PROTOCOL` | No | `http/protobuf` | Only supported export protocol; other values are rejected when export is enabled |
| `OTEL_EXPORTER_OTLP_HEADERS` | No | Empty | Comma-separated OTLP request headers; treat the value as a secret when it contains an API key |
| `OTEL_SERVICE_NAME` | No | `slidesage-api` or `slidesage-worker` | Resource service name on all signals |
| `OTEL_SERVICE_VERSION` | No | Empty | Resource service version |
| `OTEL_RESOURCE_ENVIRONMENT` | No | `ENVIRONMENT`, then `NODE_ENV`, then `development` | Deployment environment label |
| `OTEL_RESOURCE_ATTRIBUTES` | No | Empty | Extra comma-separated OpenTelemetry resource attributes |
| `OTEL_TRACES_EXPORTER` | No | `otlp` | Set to `none` to disable trace export |
| `OTEL_METRICS_EXPORTER` | No | `otlp` | Set to `none` to disable metric export |
| `OTEL_LOGS_EXPORTER` | No | `otlp` | Set to `none` to disable OTLP logs, for example when another integration collects stdout |
| `OTEL_TRACES_SAMPLING_RATIO` | No | `1` | Head-sampling ratio for root spans between 0 and 1 |
| `OTEL_METRIC_EXPORT_INTERVAL` | No | `60000` | Metric export interval in milliseconds |
| `GEN_AI_CAPTURE_CONTENT` | No | `false` | Capture provider prompts/responses on traces; omit values above 256 KiB |

- `OTEL_SDK_DISABLED=true` disables export regardless of endpoint. See [Observability](OBSERVABILITY.md) for signals and Datadog setup.

## BYOK credential encryption

| Variable | Required | Description |
| --- | --- | --- |
| `BYOK_ENCRYPTION_KEY_CURRENT_VERSION` | For BYOK | Active encryption key version, normally `1` initially |
| `BYOK_ENCRYPTION_KEY` | For BYOK | Base64-encoded 32-byte AES-GCM key (active version `1`) |

- API and worker use these keys to encrypt user credentials. They never reach browser bundles.
- Version 1 uses `BYOK_ENCRYPTION_KEY`; higher versions use `BYOK_ENCRYPTION_KEY_V<n>`. The selector is non-secret; every key value is secret. Retain keys while stored credentials reference them.
