-- +goose Up
-- Passkeys are discoverable WebAuthn credentials. credential holds the full
-- go-webauthn record, including flags and the sign count updated on each login.
CREATE TABLE passkeys (
	id text PRIMARY KEY,
	user_id text NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	credential_id bytea NOT NULL UNIQUE,
	credential jsonb NOT NULL,
	name varchar(100) NOT NULL,
	created_at timestamptz NOT NULL DEFAULT NOW(),
	last_used_at timestamptz
);

CREATE INDEX passkeys_user_id_idx ON passkeys(user_id);

-- Ceremony state between the options and verification requests. Each row is
-- consumed once; user_id is set for registration and null for sign-in.
CREATE TABLE webauthn_challenges (
	id text PRIMARY KEY,
	user_id text REFERENCES users(id) ON DELETE CASCADE,
	ceremony varchar(16) NOT NULL CHECK (ceremony IN ('registration', 'sign-in')),
	session jsonb NOT NULL,
	expires_at timestamptz NOT NULL
);

CREATE INDEX webauthn_challenges_expires_at_idx ON webauthn_challenges(expires_at);

-- +goose Down
DROP TABLE webauthn_challenges;
DROP TABLE passkeys;
