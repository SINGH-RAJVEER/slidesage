# Authentication

- `apps/api/internal/auth` owns password, emailed-code, and passkey sign-in, verification and reset OTPs, Google and GitHub OAuth, JWT cookies, and sign-out.
- Browser requests must include credentials. API clients may send the same JWT as `Authorization: Bearer <jwt>`.

## Configuration

Required production values:

```dotenv
AUTH_SECRET=replace-with-at-least-32-random-characters
BASE_URL=https://api.slidesage.app
BETTER_AUTH_TRUSTED_ORIGINS=https://slidesage.app,https://www.slidesage.app
CORS_ORIGINS=https://slidesage.app,https://www.slidesage.app
```

- Production email goes through Cloudflare Email Service. The edge Worker injects `EMAIL_GATEWAY_URL` and `EMAIL_GATEWAY_TOKEN` once the `EMAIL_GATEWAY_TOKEN` Worker secret exists. Without them the API falls back to `RESEND_API_KEY` and `RESEND_FROM_EMAIL`.

- Set `VITE_API_URL=https://api.slidesage.app` when building the web app, without an `/api` suffix.
- Allow frontend origins in CORS and the OAuth callback trusted-origin list. Trusted origins fall back to `CORS_ORIGINS`.
- HTTPS auth initialization requires `AUTH_SECRET` to contain at least 32 characters.
- Local defaults are API `http://localhost:8000` and frontend `http://localhost:5173`.
- Google OAuth needs `GOOGLE_CLIENT_ID` and `GOOGLE_CLIENT_SECRET`; GitHub needs `GITHUB_CLIENT_ID` and `GITHUB_CLIENT_SECRET`.
- Register `${BASE_URL}/auth/callback/google` and `${BASE_URL}/auth/callback/github` with the providers.

## Primary endpoints

| Method | Path | Purpose |
| --- | --- | --- |
| `POST` | `/auth/sign-up/email` | Create an account, with or without a password |
| `POST` | `/auth/email-otp/send-verification-otp` | Send or replace a verification OTP, or a sign-in OTP with `type: "sign-in"` |
| `POST` | `/auth/email-otp/verify-email` | Verify email and issue a JWT |
| `POST` | `/auth/sign-in/email` | Sign in with a password |
| `POST` | `/auth/sign-in/email-otp` | Sign in with an emailed OTP, optionally setting a password, and issue a JWT |
| `POST` | `/auth/sign-in/options` | Report whether an account can sign in with a password |
| `POST` | `/auth/sign-in/passkey/options` | Start passkey sign-in without an email address |
| `POST` | `/auth/sign-in/passkey` | Verify a passkey assertion and issue a JWT |
| `POST` | `/auth/sign-in/social` | Start OAuth |
| `POST` | `/auth/email-otp/request-password-reset` | Send or replace a reset OTP |
| `POST` | `/auth/email-otp/reset-password` | Reset or set a password using an OTP |
| `GET` | `/auth/get-session` | Validate the JWT and return the current user |
| `POST` | `/auth/sign-out` | Clear the cookie |
| `GET` | `/auth/callback/google` | Complete Google OAuth |
| `GET` | `/auth/callback/github` | Complete GitHub OAuth |
| `POST` | `/profile/email/verify` | Complete an authenticated email change |
| `GET` | `/profile/passkeys` | List the signed-in account's passkeys and registration availability |
| `POST` | `/profile/passkeys/options` | Start passkey registration for the signed-in account |
| `POST` | `/profile/passkeys` | Verify and save a passkey for the signed-in account |
| `DELETE` | `/profile/passkeys/{id}` | Remove a passkey from the signed-in account |

- Use `libs/ui/lib/auth-client.ts` for browser flows. Its `AuthError` exposes backend codes such as `EMAIL_NOT_VERIFIED` and `INVALID_EMAIL_OR_PASSWORD`.
- Auth failures with codes use top-level `code` and `message` fields.

## Passkeys

- Sign in with an existing method and open Profile → Passkeys to create a passkey. Give it a name so you can recognize it later. Each account can store up to 20 passkeys.
- Choose **Sign in with a passkey** below the “or” divider on the sign-in page. The browser can find the saved credential without an email address. The device verifies you with a screen lock, PIN, or biometrics.
- Removing a passkey in Profile prevents future sign-ins with that credential. The device or password manager may still list its copy until you remove it there.
- Both options endpoints return `{ challengeId, options }`. Send `challengeId` and the serialized WebAuthn `credential` in the finish request. Registration accepts an optional `name`. Sign-in accepts optional `rememberMe` and uses the same JWT cookie as other sign-in methods.
- Migration 42 adds the credential and challenge tables. Challenges expire after five minutes and each finish request consumes its challenge once. The API verifies the frontend origin, the relying party ID, and user verification in both ceremonies.
- Use `http://localhost:5173` locally. Production uses HTTPS and the frontend domain `slidesage.app` as the relying party ID. Keep that ID stable because enrolled passkeys are scoped to it. See [environment variables](ENVIRONMENT_VARIABLES.md) for the origin settings.

Set `WEBAUTHN_PREFER_ML_DSA=true` on the API to offer ML-DSA-44, ML-DSA-65, and ML-DSA-87 ahead of the usual classical algorithms for new registrations. The browser and authenticator choose an algorithm they support from the list. Existing passkeys keep their original algorithm, so using ML-DSA requires enrolling a new credential on a compatible browser and authenticator. Turning the preference off restores the classical-only registration list. Passkeys enrolled while it was on can still sign in.

## Signing out in the browser

- `AuthContext.signOut` immediately clears the local user, cached balance, and pending auth refreshes.
- It sends `/auth/sign-out` with `keepalive` and redirects to `/sign-in` when the request settles or after one second.
- Failed requests are logged without throwing. Repeated presses during sign-out are ignored.

## Password and email changes

- Profile keeps unfinished name, email, and avatar URL edits in browser storage per account, including which forms were open. Returning or refreshing restores them after loading the saved profile. Save and Cancel clear the corresponding name or email draft. Password fields are never stored and must be entered again after leaving the page.
- `PUT /profile` requires a JWT and current-password verification for security changes.
- Password changes require `currentPassword` and `newPassword`, write a salted scrypt hash, and cannot include name or email changes.
- `GET /profile` returns `hasPassword` next to `user`. It is false for passwordless accounts, OAuth-only accounts, and migration-36 markers.
- Without a password, the profile page offers "Set password". It requests a reset OTP for the account email, then submits the code and new password to `/auth/email-otp/reset-password`, which leaves the current session untouched.
- Accounts without a password cannot change their email until they set one.
- Email changes require `currentPassword`. The API sends a user-bound six-digit OTP to the normalized new address and returns `pending_email` and `verification_required`; the existing email stays unchanged.
- `/profile/email/verify` accepts `email` and `otp`, atomically consumes the code, updates the verified email, and invalidates relevant OTPs for both addresses.
- Users who forgot their password must complete the reset OTP flow before changing email.
- Password changes and resets leave existing JWTs valid until expiry.
- Migration 36 replaced unsalted SHA-256, PBKDF2, and old `email`-provider credentials with unusable markers. Affected users must reset their password.

## OTP delivery

- Addresses are trimmed and lowercased. Codes contain six digits and expire after 15 minutes.
- Replacement is serialized by identifier. The previous code remains valid until the email provider accepts the replacement email.
- Delivery failure deletes only the new code and preserves the previous one. A delivered email-change replacement invalidates older pending codes for that user.
- Provider errors, the delivery timeout, and missing production credentials return `503` with `Email delivery is temporarily unavailable`.
- `EMAIL_DELIVERY_TIMEOUT_MS` defaults to 10 seconds.
- Without either provider configured, OTP requests return `503`, in development too. The code is never logged. Configure a Resend test sender to receive OTPs locally.
- Email and IP [rate limits](RATE_LIMITING.md) apply to OTP, sign-in, and sign-up routes.

## Behavior

- A password is optional at sign-up. Without one, the API creates no `credential` account and the user signs in with emailed codes.
- New email users must verify their email. Successful verification signs them in.
- Sign-in OTPs use the identifier `sign-in-otp-<email>`. Requests for unknown addresses return `404 ACCOUNT_NOT_FOUND` and send nothing; sign-in codes never create accounts.
- `/auth/sign-in/email-otp` accepts `email`, `otp`, and optional `password` and `rememberMe`. It consumes the code, marks the email verified, and sets the JWT cookie. A `password` of at least 8 characters is validated before the code is checked and saved in the same transaction that consumes it. The `/auth/sign-in/` email and IP rate limits bound guessing.
- `/auth/sign-in/options` accepts `email` and returns `{ "hasPassword": bool }`, or `404 ACCOUNT_NOT_FOUND`. A password counts only when the credential holds a salted scrypt hash. The response reveals whether an account has a password, not only whether it exists; the `/auth/sign-in/` limits bound probing.
- The web sign-in page asks for the email first. Continue calls `/auth/sign-in/options` and shows two buttons: "Sign in with a code" emails a code and opens `/sign-in/verify?mode=sign-in`; "Sign in with password" opens the password form, or `/sign-in/create-password` when the account has no password.
- `/sign-in/create-password` takes a password and confirmation, emails a sign-in code, and submits the code with the password to `/auth/sign-in/email-otp`, which saves the password and signs the user in. The password stays in component state only.
- Password resets create a `credential` account for users without one, so the reset flow also sets a first password.
- Correct-password sign-in and repeated sign-up for an unverified address send a fresh OTP and open verification. Sign-up for a verified address returns `Email already in use`.
- Reset requests for unknown addresses return `404 ACCOUNT_NOT_FOUND` and send nothing. This exposes account existence; email and IP limits bound probing.
- Unverified accounts without a linked OAuth provider expire after 24 hours. Cleanup preserves accounts with active verification or sign-in codes or linked OAuth providers and removes associated OTPs with deleted accounts.
- Resend controls stay disabled during cooldown; the cooldown text confirms resending.
- Session responses include server-owned `slideTokens`.
- The frontend retries transient session lookup failures. Focus revalidation runs only when the last check is at least five minutes old, and overlapping checks share a request.
- Auth transitions invalidate older checks. Generation and payment responses update balances directly.

## JWT tokens

- `github.com/golang-jwt/jwt/v5` signs HS256 tokens with `AUTH_SECRET` and verifies the signing method and required, unexpired `exp`.
- Claims include user ID in `sub`, email, `exp`, and `iat`.
- Tokens expire 7 days after issue, the `Config.JWTTTL` default; no environment variable overrides it. Tokens are not refreshed, so users sign in again after expiry.
- The HTTP-only `slidesage_token` cookie contains the JWT. Local HTTP uses `SameSite=Lax`; HTTPS uses `Secure` and `SameSite=None`.
- Remember me is enabled by default and sets cookie expiry. Clearing it creates a browser-session cookie; JWT expiry still applies.
- Sign-out clears the cookie. Issued bearer tokens remain valid until expiry because there is no server-side session store.
