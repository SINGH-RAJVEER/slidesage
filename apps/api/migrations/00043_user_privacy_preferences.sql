-- +goose Up
-- Optional telemetry each user can turn off in settings. Diagnostics covers the
-- traces of their requests and generations; personalized ads lets AdSense use
-- cookies to tailor ads. Logs and aggregate metrics are strictly necessary and
-- have no switch.
ALTER TABLE "users" ADD COLUMN IF NOT EXISTS "diagnostics_enabled" boolean NOT NULL DEFAULT true;
ALTER TABLE "users" ADD COLUMN IF NOT EXISTS "personalized_ads" boolean NOT NULL DEFAULT true;

-- +goose Down
ALTER TABLE "users" DROP COLUMN IF EXISTS "personalized_ads";
ALTER TABLE "users" DROP COLUMN IF EXISTS "diagnostics_enabled";
