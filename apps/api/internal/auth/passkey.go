package auth

import (
	"bytes"
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"log"
	"net"
	"net/http"
	"net/url"
	"strings"
	"time"
	"unicode/utf8"

	"github.com/go-webauthn/webauthn/protocol"
	"github.com/go-webauthn/webauthn/protocol/webauthncose"
	"github.com/go-webauthn/webauthn/webauthn"
	"github.com/jackc/pgx/v5/pgconn"
)

var (
	ErrPasskeysUnavailable = errors.New("passkeys are not configured")
	ErrInvalidPasskey      = errors.New("passkey could not be verified")
	ErrPasskeyExists       = errors.New("this passkey is already registered")
	ErrPasskeyLimit        = errors.New("remove a passkey before adding another")
	ErrPasskeyName         = errors.New("passkey name must be at most 100 characters")
)

const (
	passkeyChallengeTTL = 5 * time.Minute
	maxPasskeysPerUser  = 20
	ceremonyRegister    = "registration"
	ceremonySignIn      = "sign-in"
)

// Passkey is the user-facing summary of a stored credential.
type Passkey struct {
	ID         string     `json:"id"`
	Name       string     `json:"name"`
	CreatedAt  time.Time  `json:"createdAt"`
	LastUsedAt *time.Time `json:"lastUsedAt"`
}

// passkeyUser adapts a user and their credentials to go-webauthn. The user
// handle is the user ID, so a discoverable sign-in names its account.
type passkeyUser struct {
	user        User
	credentials []webauthn.Credential
}

func (user passkeyUser) WebAuthnID() []byte { return []byte(user.user.ID) }

func (user passkeyUser) WebAuthnName() string { return user.user.Email }

func (user passkeyUser) WebAuthnDisplayName() string {
	if strings.TrimSpace(user.user.Name) != "" {
		return user.user.Name
	}
	return user.user.Email
}

func (user passkeyUser) WebAuthnCredentials() []webauthn.Credential { return user.credentials }

// defaultRPID picks the host of the first origin that can be a relying party
// ID. IP addresses cannot, so http://127.0.0.1 origins are skipped.
func defaultRPID(origins []string) string {
	for _, origin := range origins {
		parsed, err := url.Parse(strings.TrimSpace(origin))
		if err != nil || parsed.Hostname() == "" || net.ParseIP(parsed.Hostname()) != nil {
			continue
		}
		return parsed.Hostname()
	}
	return ""
}

func newWebAuthn(config Config) (*webauthn.WebAuthn, error) {
	if config.WebAuthnRPID == "" || len(config.WebAuthnOrigins) == 0 {
		return nil, ErrPasskeysUnavailable
	}
	return webauthn.New(&webauthn.Config{
		RPID:          config.WebAuthnRPID,
		RPDisplayName: "Slide Sage",
		RPOrigins:     config.WebAuthnOrigins,
		AuthenticatorSelection: protocol.AuthenticatorSelection{
			UserVerification: protocol.VerificationRequired,
		},
	})
}

func (service *Service) passkeys() (*webauthn.WebAuthn, error) {
	if service.webAuthn == nil {
		return nil, ErrPasskeysUnavailable
	}
	return service.webAuthn, nil
}

// BeginPasskeyRegistration returns creation options for a signed-in user. The
// user's existing passkeys are excluded so one authenticator is not added twice.
func (service *Service) BeginPasskeyRegistration(ctx context.Context, userID string) (string, protocol.PublicKeyCredentialCreationOptions, error) {
	webAuthn, err := service.passkeys()
	if err != nil {
		return "", protocol.PublicKeyCredentialCreationOptions{}, err
	}
	user, err := service.loadPasskeyUser(ctx, userID)
	if err != nil {
		return "", protocol.PublicKeyCredentialCreationOptions{}, err
	}
	if len(user.credentials) >= maxPasskeysPerUser {
		return "", protocol.PublicKeyCredentialCreationOptions{}, ErrPasskeyLimit
	}
	exclusions := make([]protocol.CredentialDescriptor, 0, len(user.credentials))
	for _, credential := range user.credentials {
		exclusions = append(exclusions, credential.Descriptor())
	}
	options := []webauthn.RegistrationOption{
		webauthn.WithResidentKeyRequirement(protocol.ResidentKeyRequirementRequired),
		webauthn.WithConveyancePreference(protocol.PreferNoAttestation),
		webauthn.WithExclusions(exclusions),
	}
	if service.config.WebAuthnPreferMLDSA {
		parameters := []protocol.CredentialParameter{
			{Type: protocol.PublicKeyCredentialType, Algorithm: webauthncose.AlgMLDSA44},
			{Type: protocol.PublicKeyCredentialType, Algorithm: webauthncose.AlgMLDSA65},
			{Type: protocol.PublicKeyCredentialType, Algorithm: webauthncose.AlgMLDSA87},
		}
		parameters = append(parameters, webauthn.CredentialParametersDefault()...)
		options = append(options, webauthn.WithCredentialParameters(parameters))
	}
	creation, session, err := webAuthn.BeginRegistration(user, options...)
	if err != nil {
		return "", protocol.PublicKeyCredentialCreationOptions{}, err
	}
	challengeID, err := service.storeChallenge(ctx, ceremonyRegister, userID, session)
	if err != nil {
		return "", protocol.PublicKeyCredentialCreationOptions{}, err
	}
	return challengeID, creation.Response, nil
}

// FinishPasskeyRegistration verifies the authenticator's response to a
// registration challenge and stores the credential.
func (service *Service) FinishPasskeyRegistration(ctx context.Context, userID, challengeID, name string, response []byte) (Passkey, error) {
	webAuthn, err := service.passkeys()
	if err != nil {
		return Passkey{}, err
	}
	name = strings.TrimSpace(name)
	if name == "" {
		name = "Passkey"
	}
	if utf8.RuneCountInString(name) > 100 || containsControlCharacter(name) {
		return Passkey{}, ErrPasskeyName
	}
	session, err := service.repository.ConsumeWebAuthnChallenge(ctx, challengeID, ceremonyRegister, userID, service.config.Now())
	if errors.Is(err, ErrNotFound) {
		return Passkey{}, ErrInvalidPasskey
	}
	if err != nil {
		return Passkey{}, err
	}
	parsed, err := protocol.ParseCredentialCreationResponseBytes(response)
	if err != nil {
		log.Printf("passkey registration parse failed: %v", err)
		return Passkey{}, ErrInvalidPasskey
	}
	user, err := service.loadPasskeyUser(ctx, userID)
	if err != nil {
		return Passkey{}, err
	}
	credential, err := webAuthn.CreateCredential(user, session, parsed)
	if err != nil {
		log.Printf("passkey registration failed: %v", err)
		return Passkey{}, ErrInvalidPasskey
	}
	id, err := randomID()
	if err != nil {
		return Passkey{}, err
	}
	return service.repository.CreatePasskey(ctx, id, userID, name, *credential, service.config.Now())
}

// BeginPasskeySignIn returns options for a discoverable sign-in. The browser
// offers every passkey it holds for this site, so no email is needed.
func (service *Service) BeginPasskeySignIn(ctx context.Context) (string, protocol.PublicKeyCredentialRequestOptions, error) {
	webAuthn, err := service.passkeys()
	if err != nil {
		return "", protocol.PublicKeyCredentialRequestOptions{}, err
	}
	assertion, session, err := webAuthn.BeginDiscoverableLogin()
	if err != nil {
		return "", protocol.PublicKeyCredentialRequestOptions{}, err
	}
	challengeID, err := service.storeChallenge(ctx, ceremonySignIn, "", session)
	if err != nil {
		return "", protocol.PublicKeyCredentialRequestOptions{}, err
	}
	return challengeID, assertion.Response, nil
}

// FinishPasskeySignIn verifies an assertion, records the authenticator's new
// state, and issues a JWT for the account the passkey belongs to.
func (service *Service) FinishPasskeySignIn(ctx context.Context, challengeID string, response []byte) (JWTAuth, User, error) {
	webAuthn, err := service.passkeys()
	if err != nil {
		return JWTAuth{}, User{}, err
	}
	session, err := service.repository.ConsumeWebAuthnChallenge(ctx, challengeID, ceremonySignIn, "", service.config.Now())
	if errors.Is(err, ErrNotFound) {
		return JWTAuth{}, User{}, ErrInvalidPasskey
	}
	if err != nil {
		return JWTAuth{}, User{}, err
	}
	parsed, err := protocol.ParseCredentialRequestResponseBytes(response)
	if err != nil {
		log.Printf("passkey sign-in parse failed: %v", err)
		return JWTAuth{}, User{}, ErrInvalidPasskey
	}
	handler := func(rawID, userHandle []byte) (webauthn.User, error) {
		ownerID, err := service.repository.PasskeyOwner(ctx, rawID)
		if err != nil {
			return nil, err
		}
		if !bytes.Equal([]byte(ownerID), userHandle) {
			return nil, errors.New("passkey user handle does not match its owner")
		}
		return service.loadPasskeyUser(ctx, ownerID)
	}
	webAuthnUser, credential, err := webAuthn.ValidatePasskeyLogin(handler, session, parsed)
	if err != nil {
		log.Printf("passkey sign-in failed: %v", err)
		return JWTAuth{}, User{}, ErrInvalidPasskey
	}
	if credential.Authenticator.CloneWarning {
		log.Printf("passkey sign-in rejected: sign count suggests a cloned authenticator")
		return JWTAuth{}, User{}, ErrInvalidPasskey
	}
	user := webAuthnUser.(passkeyUser).user
	if err := service.repository.UpdatePasskeyCredential(ctx, user.ID, *credential, service.config.Now()); err != nil {
		return JWTAuth{}, User{}, err
	}
	token, err := service.issueJWT(ctx, user.ID)
	if err != nil {
		return JWTAuth{}, User{}, err
	}
	return token, user, nil
}

func (service *Service) ListPasskeys(ctx context.Context, userID string) ([]Passkey, error) {
	return service.repository.PasskeysByUser(ctx, userID)
}

func (service *Service) DeletePasskey(ctx context.Context, userID, passkeyID string) error {
	return service.repository.DeletePasskey(ctx, userID, passkeyID)
}

func (service *Service) loadPasskeyUser(ctx context.Context, userID string) (passkeyUser, error) {
	user, err := service.repository.UserByID(ctx, userID)
	if err != nil {
		return passkeyUser{}, err
	}
	credentials, err := service.repository.PasskeyCredentials(ctx, userID)
	if err != nil {
		return passkeyUser{}, err
	}
	return passkeyUser{user: user, credentials: credentials}, nil
}

func (service *Service) storeChallenge(ctx context.Context, ceremony, userID string, session *webauthn.SessionData) (string, error) {
	id, err := randomID()
	if err != nil {
		return "", err
	}
	value, err := json.Marshal(session)
	if err != nil {
		return "", err
	}
	now := service.config.Now()
	if err := service.repository.CreateWebAuthnChallenge(ctx, id, ceremony, userID, value, now.Add(passkeyChallengeTTL), now); err != nil {
		return "", err
	}
	return id, nil
}

// CreateWebAuthnChallenge stores ceremony state and prunes expired rows, so
// abandoned ceremonies do not accumulate.
func (repository *Repository) CreateWebAuthnChallenge(ctx context.Context, id, ceremony, userID string, session []byte, expiresAt, now time.Time) error {
	if _, err := repository.database.ExecContext(ctx, `DELETE FROM webauthn_challenges WHERE expires_at <= $1`, now); err != nil {
		return err
	}
	_, err := repository.database.ExecContext(ctx, `INSERT INTO webauthn_challenges (id, user_id, ceremony, session, expires_at) VALUES ($1, NULLIF($2, ''), $3, $4, $5)`, id, userID, ceremony, session, expiresAt)
	return err
}

// ConsumeWebAuthnChallenge deletes and returns a live challenge in one
// statement, so a replayed response cannot reuse it.
func (repository *Repository) ConsumeWebAuthnChallenge(ctx context.Context, id, ceremony, userID string, now time.Time) (webauthn.SessionData, error) {
	var value []byte
	err := repository.database.QueryRowContext(ctx, `DELETE FROM webauthn_challenges WHERE id = $1 AND ceremony = $2 AND user_id IS NOT DISTINCT FROM NULLIF($3, '') AND expires_at > $4 RETURNING session`, id, ceremony, userID, now).Scan(&value)
	if errors.Is(err, sql.ErrNoRows) {
		return webauthn.SessionData{}, ErrNotFound
	}
	if err != nil {
		return webauthn.SessionData{}, err
	}
	var session webauthn.SessionData
	if err := json.Unmarshal(value, &session); err != nil {
		return webauthn.SessionData{}, err
	}
	return session, nil
}

func (repository *Repository) CreatePasskey(ctx context.Context, id, userID, name string, credential webauthn.Credential, now time.Time) (Passkey, error) {
	value, err := json.Marshal(credential)
	if err != nil {
		return Passkey{}, err
	}
	transaction, err := repository.database.BeginTx(ctx, &sql.TxOptions{Isolation: sql.LevelReadCommitted})
	if err != nil {
		return Passkey{}, err
	}
	defer transaction.Rollback()

	// Serialize registrations for this user so concurrent ceremonies share the cap.
	var owner string
	if err := transaction.QueryRowContext(ctx, `SELECT id FROM users WHERE id = $1 FOR NO KEY UPDATE`, userID).Scan(&owner); errors.Is(err, sql.ErrNoRows) {
		return Passkey{}, ErrNotFound
	} else if err != nil {
		return Passkey{}, err
	}
	var count int
	if err := transaction.QueryRowContext(ctx, `SELECT COUNT(*) FROM passkeys WHERE user_id = $1`, userID).Scan(&count); err != nil {
		return Passkey{}, err
	}
	if count >= maxPasskeysPerUser {
		return Passkey{}, ErrPasskeyLimit
	}
	_, err = transaction.ExecContext(ctx, `INSERT INTO passkeys (id, user_id, credential_id, credential, name, created_at) VALUES ($1, $2, $3, $4, $5, $6)`, id, userID, credential.ID, value, name, now)
	var pgError *pgconn.PgError
	if errors.As(err, &pgError) && pgError.Code == "23505" {
		return Passkey{}, ErrPasskeyExists
	}
	if err != nil {
		return Passkey{}, err
	}
	if err := transaction.Commit(); err != nil {
		return Passkey{}, err
	}
	return Passkey{ID: id, Name: name, CreatedAt: now}, nil
}

func (repository *Repository) PasskeyOwner(ctx context.Context, credentialID []byte) (string, error) {
	var userID string
	err := repository.database.QueryRowContext(ctx, `SELECT user_id FROM passkeys WHERE credential_id = $1`, credentialID).Scan(&userID)
	if errors.Is(err, sql.ErrNoRows) {
		return "", ErrNotFound
	}
	return userID, err
}

func (repository *Repository) PasskeyCredentials(ctx context.Context, userID string) ([]webauthn.Credential, error) {
	rows, err := repository.database.QueryContext(ctx, `SELECT credential FROM passkeys WHERE user_id = $1 ORDER BY created_at`, userID)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	credentials := []webauthn.Credential{}
	for rows.Next() {
		var value []byte
		if err := rows.Scan(&value); err != nil {
			return nil, err
		}
		var credential webauthn.Credential
		if err := json.Unmarshal(value, &credential); err != nil {
			return nil, fmt.Errorf("decode passkey credential: %w", err)
		}
		credentials = append(credentials, credential)
	}
	return credentials, rows.Err()
}

func (repository *Repository) PasskeysByUser(ctx context.Context, userID string) ([]Passkey, error) {
	rows, err := repository.database.QueryContext(ctx, `SELECT id, name, created_at, last_used_at FROM passkeys WHERE user_id = $1 ORDER BY created_at`, userID)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	passkeys := []Passkey{}
	for rows.Next() {
		var passkey Passkey
		if err := rows.Scan(&passkey.ID, &passkey.Name, &passkey.CreatedAt, &passkey.LastUsedAt); err != nil {
			return nil, err
		}
		passkeys = append(passkeys, passkey)
	}
	return passkeys, rows.Err()
}

// UpdatePasskeyCredential writes back the sign count and flags from a login,
// as go-webauthn requires for clone detection and backup-state checks.
func (repository *Repository) UpdatePasskeyCredential(ctx context.Context, userID string, credential webauthn.Credential, now time.Time) error {
	value, err := json.Marshal(credential)
	if err != nil {
		return err
	}
	// Recheck the counter at write time. Another assertion may have advanced it
	// during verification. Authenticators without a counter keep returning zero.
	var id string
	err = repository.database.QueryRowContext(ctx, `
		UPDATE passkeys
		SET credential = $3, last_used_at = GREATEST(last_used_at, $4)
		WHERE user_id = $1 AND credential_id = $2
		AND (
			COALESCE((credential #>> '{authenticator,signCount}')::bigint, 0) < $5
			OR ($5 = 0 AND COALESCE((credential #>> '{authenticator,signCount}')::bigint, 0) = 0)
		)
		RETURNING id
	`, userID, credential.ID, value, now, int64(credential.Authenticator.SignCount)).Scan(&id)
	if errors.Is(err, sql.ErrNoRows) {
		return ErrInvalidPasskey
	}
	return err
}

func (repository *Repository) DeletePasskey(ctx context.Context, userID, passkeyID string) error {
	result, err := repository.database.ExecContext(ctx, `DELETE FROM passkeys WHERE id = $1 AND user_id = $2`, passkeyID, userID)
	if err != nil {
		return err
	}
	if affected, err := result.RowsAffected(); err != nil {
		return err
	} else if affected == 0 {
		return ErrNotFound
	}
	return nil
}

func RegisterPasskeyRoutes(mux *http.ServeMux, service *Service) {
	// Sign-in routes sit under /auth/sign-in/ so the sign-in IP limit applies.
	mux.HandleFunc("POST /auth/sign-in/passkey/options", service.passkeySignInOptionsHandler)
	mux.HandleFunc("POST /auth/sign-in/passkey", service.passkeySignInHandler)
	mux.HandleFunc("GET /profile/passkeys", service.listPasskeysHandler)
	mux.HandleFunc("POST /profile/passkeys/options", service.passkeyRegistrationOptionsHandler)
	mux.HandleFunc("POST /profile/passkeys", service.passkeyRegistrationHandler)
	mux.HandleFunc("DELETE /profile/passkeys/{id}", service.deletePasskeyHandler)
}

func (service *Service) passkeySignInOptionsHandler(writer http.ResponseWriter, request *http.Request) {
	challengeID, options, err := service.BeginPasskeySignIn(request.Context())
	if err != nil {
		writePasskeyError(writer, err)
		return
	}
	writeJSON(writer, http.StatusOK, map[string]any{"challengeId": challengeID, "options": options})
}

func (service *Service) passkeySignInHandler(writer http.ResponseWriter, request *http.Request) {
	var body struct {
		ChallengeID string          `json:"challengeId"`
		Credential  json.RawMessage `json:"credential"`
		RememberMe  *bool           `json:"rememberMe"`
	}
	if !decodeJSON(writer, request, &body) {
		return
	}
	session, user, err := service.FinishPasskeySignIn(request.Context(), body.ChallengeID, body.Credential)
	if err != nil {
		writePasskeyError(writer, err)
		return
	}
	persistent := body.RememberMe == nil || *body.RememberMe
	service.setJWTCookieWithPersistence(writer, session, persistent)
	service.syncDiagnosticsCookie(writer, request, user.DiagnosticsEnabled)
	writeJSON(writer, http.StatusOK, map[string]any{"token": session.Token, "user": user})
}

func (service *Service) listPasskeysHandler(writer http.ResponseWriter, request *http.Request) {
	_, user, ok := service.requireJWT(writer, request)
	if !ok {
		return
	}
	passkeys, err := service.ListPasskeys(request.Context(), user.ID)
	if err != nil {
		writeError(writer, http.StatusInternalServerError, "Unable to load passkeys")
		return
	}
	writeJSON(writer, http.StatusOK, map[string]any{"passkeys": passkeys, "available": service.webAuthn != nil})
}

func (service *Service) passkeyRegistrationOptionsHandler(writer http.ResponseWriter, request *http.Request) {
	_, user, ok := service.requireJWT(writer, request)
	if !ok {
		return
	}
	challengeID, options, err := service.BeginPasskeyRegistration(request.Context(), user.ID)
	if err != nil {
		writePasskeyError(writer, err)
		return
	}
	writeJSON(writer, http.StatusOK, map[string]any{"challengeId": challengeID, "options": options})
}

func (service *Service) passkeyRegistrationHandler(writer http.ResponseWriter, request *http.Request) {
	_, user, ok := service.requireJWT(writer, request)
	if !ok {
		return
	}
	var body struct {
		ChallengeID string          `json:"challengeId"`
		Name        string          `json:"name"`
		Credential  json.RawMessage `json:"credential"`
	}
	if !decodeJSON(writer, request, &body) {
		return
	}
	passkey, err := service.FinishPasskeyRegistration(request.Context(), user.ID, body.ChallengeID, body.Name, body.Credential)
	if err != nil {
		writePasskeyError(writer, err)
		return
	}
	writeJSON(writer, http.StatusOK, map[string]any{"passkey": passkey})
}

func (service *Service) deletePasskeyHandler(writer http.ResponseWriter, request *http.Request) {
	_, user, ok := service.requireJWT(writer, request)
	if !ok {
		return
	}
	if err := service.DeletePasskey(request.Context(), user.ID, request.PathValue("id")); err != nil {
		if errors.Is(err, ErrNotFound) {
			writeError(writer, http.StatusNotFound, "Passkey not found")
			return
		}
		writeError(writer, http.StatusInternalServerError, "Unable to remove passkey")
		return
	}
	writeJSON(writer, http.StatusOK, map[string]bool{"success": true})
}

func writePasskeyError(writer http.ResponseWriter, err error) {
	switch {
	case errors.Is(err, ErrPasskeysUnavailable):
		writeErrorCode(writer, http.StatusServiceUnavailable, "Passkeys are not available right now", "PASSKEYS_UNAVAILABLE")
	case errors.Is(err, ErrInvalidPasskey):
		writeErrorCode(writer, http.StatusUnauthorized, "Passkey could not be verified. Try again or use another sign-in method.", "INVALID_PASSKEY")
	case errors.Is(err, ErrPasskeyExists):
		writeErrorCode(writer, http.StatusConflict, "This passkey is already registered", "PASSKEY_EXISTS")
	case errors.Is(err, ErrPasskeyLimit):
		writeErrorCode(writer, http.StatusConflict, "Remove a passkey before adding another", "PASSKEY_LIMIT")
	case errors.Is(err, ErrPasskeyName):
		writeError(writer, http.StatusBadRequest, "Passkey name must be at most 100 characters")
	case errors.Is(err, ErrNotFound):
		writeError(writer, http.StatusNotFound, "User not found")
	default:
		log.Printf("passkey request failed: %v", err)
		writeError(writer, http.StatusInternalServerError, "Unable to complete the passkey request")
	}
}
