# Production infrastructure

The React frontend runs on Cloudflare Pages, and the Go API and River worker run in Cloudflare Containers. PostgreSQL and pgvector run on Neon. See [Cloudflare deployment](CLOUDFLARE_DEPLOYMENT.md) for setup, recovery, and runtime checks.

| Component | Configuration |
| --- | --- |
| Frontend | Pages project `slidesage`, domain `slidesage.app`, Vite output `apps/web/dist` |
| Public API | Edge Worker custom domain `api.slidesage.app`, fixed API Container on port 8000 |
| Generation | Fixed private generation Container, River jobs stored in PostgreSQL, readiness port 8080 |
| Converter | Separate loopback process in each application Container on port 8090 |
| PostgreSQL | Neon project on PostgreSQL 18 with pgvector |
| Database connection | Neon pooler host over TLS (`sslmode=require`), stored only in the `APP_ENV` Worker secret |
| Images | Private R2 bucket `slidesage-objects`, authenticated gateway, existing API authorization |
| Read cache | Disabled; PostgreSQL remains authoritative |
| Lifecycle | On demand: the API sleeps after five idle minutes, the worker exits after five minutes with an empty queue, graceful image replacement |
| Maintenance | Generation worker runs recovery and cleanup on start and every 15 minutes while up; a six-hourly Cron starts it |
| Backups and migrations | Neon point-in-time restore and [automated release migrations](CI_CD.md#schema-changes-and-rollback) through the direct endpoint |

Both roles use `lite` instances (1/16 vCPU, 256 MiB, 2 GB disk). Measured peaks, converter included, were under 64 MiB of memory and 50 MB of disk on `standard-1`; recheck peak memory from `containersMetricsAdaptiveGroups` after real generations and raise only a role that approaches the limit. Containers are billed resources and their disks are ephemeral. See [Cloudflare limits](https://developers.cloudflare.com/containers/platform/limits/) and [lifecycle](https://developers.cloudflare.com/containers/concepts/architecture/).

Preserve all auth and BYOK encryption keys. [Migrations and recovery](CLOUDFLARE_DEPLOYMENT.md#migrations-and-recovery) covers the database; [CI/CD](CI_CD.md) covers releases.
