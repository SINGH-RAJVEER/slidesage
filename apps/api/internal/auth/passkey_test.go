package auth

import (
	"context"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/sha256"
	"database/sql"
	"encoding/base64"
	"encoding/binary"
	"encoding/hex"
	"encoding/json"
	"errors"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"strings"
	"testing"
	"time"

	"github.com/go-webauthn/webauthn/protocol"
	"github.com/go-webauthn/webauthn/protocol/webauthncbor"
	"github.com/go-webauthn/webauthn/webauthn"
	_ "github.com/jackc/pgx/v5/stdlib"
)

func TestDefaultRPIDSkipsIPOrigins(t *testing.T) {
	cases := []struct {
		origins []string
		want    string
	}{
		{[]string{"https://slidesage.app", "https://www.slidesage.app"}, "slidesage.app"},
		{[]string{"http://127.0.0.1:5173", "http://localhost:5173"}, "localhost"},
		{[]string{"http://127.0.0.1:5173"}, ""},
		{nil, ""},
	}
	for _, testCase := range cases {
		if got := defaultRPID(testCase.origins); got != testCase.want {
			t.Errorf("defaultRPID(%v) = %q, want %q", testCase.origins, got, testCase.want)
		}
	}
}

const testOrigin = "http://localhost:5173"

// softwareAuthenticator is a minimal ES256 authenticator with "none"
// attestation, enough to drive both ceremonies end to end.
type softwareAuthenticator struct {
	key              *ecdsa.PrivateKey
	credentialID     []byte
	userHandle       []byte
	signCount        uint32
	skipVerification bool
}

func encode(data []byte) string { return base64.RawURLEncoding.EncodeToString(data) }

func clientData(t *testing.T, ceremony, challenge string) []byte {
	t.Helper()
	value, err := json.Marshal(map[string]string{"type": ceremony, "challenge": challenge, "origin": testOrigin})
	if err != nil {
		t.Fatal(err)
	}
	return value
}

func (authenticator *softwareAuthenticator) register(t *testing.T, rpID, challenge string, userHandle []byte) []byte {
	t.Helper()
	key, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	authenticator.key = key
	authenticator.credentialID = make([]byte, 32)
	_, _ = rand.Read(authenticator.credentialID)
	authenticator.userHandle = userHandle
	publicKey, err := key.PublicKey.Bytes()
	if err != nil {
		t.Fatal(err)
	}
	coseKey, err := webauthncbor.Marshal(map[int]any{1: 2, 3: -7, -1: 1, -2: publicKey[1:33], -3: publicKey[33:65]})
	if err != nil {
		t.Fatal(err)
	}
	rpHash := sha256.Sum256([]byte(rpID))
	authData := append([]byte{}, rpHash[:]...)
	authData = append(authData, 0x45, 0, 0, 0, 0)
	authData = append(authData, make([]byte, 16)...)
	authData = binary.BigEndian.AppendUint16(authData, uint16(len(authenticator.credentialID)))
	authData = append(authData, authenticator.credentialID...)
	authData = append(authData, coseKey...)
	attestation, err := webauthncbor.Marshal(map[string]any{"fmt": "none", "attStmt": map[string]any{}, "authData": authData})
	if err != nil {
		t.Fatal(err)
	}
	response, err := json.Marshal(map[string]any{
		"id":    encode(authenticator.credentialID),
		"rawId": encode(authenticator.credentialID),
		"type":  "public-key",
		"response": map[string]string{
			"clientDataJSON":    encode(clientData(t, "webauthn.create", challenge)),
			"attestationObject": encode(attestation),
		},
	})
	if err != nil {
		t.Fatal(err)
	}
	return response
}

func (authenticator *softwareAuthenticator) assert(t *testing.T, rpID, challenge string) []byte {
	t.Helper()
	authenticator.signCount++
	rpHash := sha256.Sum256([]byte(rpID))
	authData := append([]byte{}, rpHash[:]...)
	flags := byte(protocol.FlagUserPresent)
	if !authenticator.skipVerification {
		flags |= byte(protocol.FlagUserVerified)
	}
	authData = append(authData, flags)
	authData = binary.BigEndian.AppendUint32(authData, authenticator.signCount)
	data := clientData(t, "webauthn.get", challenge)
	dataHash := sha256.Sum256(data)
	digest := sha256.Sum256(append(append([]byte{}, authData...), dataHash[:]...))
	signature, err := ecdsa.SignASN1(rand.Reader, authenticator.key, digest[:])
	if err != nil {
		t.Fatal(err)
	}
	response, err := json.Marshal(map[string]any{
		"id":    encode(authenticator.credentialID),
		"rawId": encode(authenticator.credentialID),
		"type":  "public-key",
		"response": map[string]string{
			"clientDataJSON":    encode(data),
			"authenticatorData": encode(authData),
			"signature":         encode(signature),
			"userHandle":        encode(authenticator.userHandle),
		},
	})
	if err != nil {
		t.Fatal(err)
	}
	return response
}

// passkeyTestService runs against a throwaway schema holding a copy of users
// and the real passkey migration, so the shared development tables stay untouched.
func passkeyTestService(t *testing.T) (*Service, *sql.DB) {
	t.Helper()
	databaseURL := os.Getenv("DATABASE_URL")
	if databaseURL == "" {
		t.Skip("DATABASE_URL is required for passkey integration tests")
	}
	admin, err := sql.Open("pgx", databaseURL)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { admin.Close() })
	if err := admin.Ping(); err != nil {
		t.Fatal(err)
	}
	suffix := make([]byte, 6)
	_, _ = rand.Read(suffix)
	schema := "passkey_test_" + hex.EncodeToString(suffix)
	if _, err := admin.Exec(`CREATE SCHEMA ` + schema); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _, _ = admin.Exec(`DROP SCHEMA ` + schema + ` CASCADE`) })
	if _, err := admin.Exec(`CREATE TABLE ` + schema + `.users (LIKE public.users INCLUDING ALL)`); err != nil {
		t.Fatal(err)
	}
	testURL, err := url.Parse(databaseURL)
	if err != nil {
		t.Fatal(err)
	}
	params := testURL.Query()
	params.Set("search_path", schema)
	testURL.RawQuery = params.Encode()
	database, err := sql.Open("pgx", testURL.String())
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { database.Close() })
	migration, err := os.ReadFile("../../migrations/00042_passkeys.sql")
	if err != nil {
		t.Fatal(err)
	}
	up, _, _ := strings.Cut(string(migration), "-- +goose Down")
	if _, err := database.Exec(up); err != nil {
		t.Fatal(err)
	}
	service, err := NewService(Config{Database: database, TrustedOrigins: []string{"http://127.0.0.1:5173", testOrigin}})
	if err != nil {
		t.Fatal(err)
	}
	return service, database
}

func TestPasskeyRegistrationAndSignIn(t *testing.T) {
	service, database := passkeyTestService(t)
	ctx := context.Background()
	if _, err := database.Exec(`INSERT INTO users (id, name, email, email_verified) VALUES ('passkey-user', 'Passkey User', 'passkey@example.test', true)`); err != nil {
		t.Fatal(err)
	}

	challengeID, creation, err := service.BeginPasskeyRegistration(ctx, "passkey-user")
	if err != nil {
		t.Fatal(err)
	}
	if creation.RelyingParty.ID != "localhost" {
		t.Fatalf("relying party ID = %q, want localhost", creation.RelyingParty.ID)
	}
	if creation.AuthenticatorSelection.ResidentKey != "required" {
		t.Fatalf("resident key requirement = %q, want required", creation.AuthenticatorSelection.ResidentKey)
	}
	if creation.AuthenticatorSelection.UserVerification != protocol.VerificationRequired {
		t.Fatal("registration must require user verification")
	}
	authenticator := &softwareAuthenticator{}
	registration := authenticator.register(t, "localhost", creation.Challenge.String(), []byte(creation.User.ID.(protocol.URLEncodedBase64)))
	passkey, err := service.FinishPasskeyRegistration(ctx, "passkey-user", challengeID, "  Laptop  ", registration)
	if err != nil {
		t.Fatal(err)
	}
	if passkey.Name != "Laptop" {
		t.Fatalf("passkey name = %q, want Laptop", passkey.Name)
	}
	if _, err := service.FinishPasskeyRegistration(ctx, "passkey-user", challengeID, "Again", registration); !errors.Is(err, ErrInvalidPasskey) {
		t.Fatalf("reused registration challenge: got %v, want ErrInvalidPasskey", err)
	}

	_, creation, err = service.BeginPasskeyRegistration(ctx, "passkey-user")
	if err != nil {
		t.Fatal(err)
	}
	if len(creation.CredentialExcludeList) != 1 {
		t.Fatalf("expected the registered passkey to be excluded, got %d exclusions", len(creation.CredentialExcludeList))
	}

	challengeID, request, err := service.BeginPasskeySignIn(ctx)
	if err != nil {
		t.Fatal(err)
	}
	if request.UserVerification != protocol.VerificationRequired {
		t.Fatal("sign-in must require user verification")
	}
	authenticator.skipVerification = true
	if _, _, err := service.FinishPasskeySignIn(ctx, challengeID, authenticator.assert(t, "localhost", request.Challenge.String())); !errors.Is(err, ErrInvalidPasskey) {
		t.Fatalf("assertion without user verification: got %v, want ErrInvalidPasskey", err)
	}
	authenticator.skipVerification = false

	mux := http.NewServeMux()
	RegisterPasskeyRoutes(mux, service)
	optionsResponse := httptest.NewRecorder()
	mux.ServeHTTP(optionsResponse, httptest.NewRequest(http.MethodPost, "/auth/sign-in/passkey/options", nil))
	var options struct {
		ChallengeID string
		Options     protocol.PublicKeyCredentialRequestOptions
	}
	if err := json.Unmarshal(optionsResponse.Body.Bytes(), &options); err != nil || optionsResponse.Code != http.StatusOK {
		t.Fatalf("request sign-in options: status %d, body %s, error %v", optionsResponse.Code, optionsResponse.Body, err)
	}
	challengeID, request = options.ChallengeID, options.Options
	assertion := authenticator.assert(t, "localhost", request.Challenge.String())
	body, err := json.Marshal(map[string]any{"challengeId": challengeID, "credential": json.RawMessage(assertion), "rememberMe": false})
	if err != nil {
		t.Fatal(err)
	}
	signInResponse := httptest.NewRecorder()
	mux.ServeHTTP(signInResponse, httptest.NewRequest(http.MethodPost, "/auth/sign-in/passkey", strings.NewReader(string(body))))
	cookies := signInResponse.Result().Cookies()
	if signInResponse.Code != http.StatusOK || len(cookies) != 1 || !cookies[0].HttpOnly || !cookies[0].Expires.IsZero() {
		t.Fatalf("expected a session cookie, got status %d and %d cookies", signInResponse.Code, len(cookies))
	}
	_, user, err := service.AuthenticateJWT(ctx, cookies[0].Value)
	if err != nil || user.ID != "passkey-user" {
		t.Fatalf("authenticate passkey session: user %q, error %v", user.ID, err)
	}
	if _, _, err := service.FinishPasskeySignIn(ctx, challengeID, assertion); !errors.Is(err, ErrInvalidPasskey) {
		t.Fatalf("replayed sign-in: got %v, want ErrInvalidPasskey", err)
	}

	// A lower sign count than the stored one means a cloned authenticator.
	authenticator.signCount--
	challengeID, request, err = service.BeginPasskeySignIn(ctx)
	if err != nil {
		t.Fatal(err)
	}
	if _, _, err := service.FinishPasskeySignIn(ctx, challengeID, authenticator.assert(t, "localhost", request.Challenge.String())); !errors.Is(err, ErrInvalidPasskey) {
		t.Fatalf("stale sign count: got %v, want ErrInvalidPasskey", err)
	}

	passkeys, err := service.ListPasskeys(ctx, "passkey-user")
	if err != nil {
		t.Fatal(err)
	}
	if len(passkeys) != 1 || passkeys[0].LastUsedAt == nil {
		t.Fatalf("expected one used passkey, got %#v", passkeys)
	}
	credentials, err := service.repository.PasskeyCredentials(ctx, "passkey-user")
	if err != nil || len(credentials) != 1 {
		t.Fatalf("load stored credential: got %d, error %v", len(credentials), err)
	}
	staleCredential := credentials[0]
	staleCredential.Authenticator.SignCount--
	if err := service.repository.UpdatePasskeyCredential(ctx, "passkey-user", staleCredential, time.Now()); !errors.Is(err, ErrInvalidPasskey) {
		t.Fatalf("writing a stale sign count: got %v, want ErrInvalidPasskey", err)
	}
	if err := service.DeletePasskey(ctx, "another-user", passkeys[0].ID); !errors.Is(err, ErrNotFound) {
		t.Fatalf("deleting another user's passkey: got %v, want ErrNotFound", err)
	}
	if err := service.DeletePasskey(ctx, "passkey-user", passkeys[0].ID); err != nil {
		t.Fatal(err)
	}
	if err := service.repository.UpdatePasskeyCredential(ctx, "passkey-user", credentials[0], time.Now()); !errors.Is(err, ErrInvalidPasskey) {
		t.Fatalf("updating a removed credential: got %v, want ErrInvalidPasskey", err)
	}

	challengeID, request, err = service.BeginPasskeySignIn(ctx)
	if err != nil {
		t.Fatal(err)
	}
	authenticator.signCount = 10
	if _, _, err := service.FinishPasskeySignIn(ctx, challengeID, authenticator.assert(t, "localhost", request.Challenge.String())); !errors.Is(err, ErrInvalidPasskey) {
		t.Fatalf("removed passkey: got %v, want ErrInvalidPasskey", err)
	}
}

func TestPasskeyRegistrationLimitAtInsert(t *testing.T) {
	service, database := passkeyTestService(t)
	ctx := context.Background()
	if _, err := database.Exec(`INSERT INTO users (id, name, email, email_verified) VALUES ('passkey-user', 'Passkey User', 'passkey@example.test', true)`); err != nil {
		t.Fatal(err)
	}
	now := time.Now()
	for i := 0; i < maxPasskeysPerUser-1; i++ {
		id := []byte{byte(i)}
		if _, err := service.repository.CreatePasskey(ctx, encode(id), "passkey-user", "Passkey", webauthn.Credential{ID: id}, now); err != nil {
			t.Fatal(err)
		}
	}
	results := make(chan error, 2)
	for _, id := range [][]byte{{100}, {101}} {
		go func() {
			_, err := service.repository.CreatePasskey(ctx, encode(id), "passkey-user", "Passkey", webauthn.Credential{ID: id}, now)
			results <- err
		}()
	}
	first, second := <-results, <-results
	if first != nil {
		first, second = second, first
	}
	if first != nil || !errors.Is(second, ErrPasskeyLimit) {
		t.Fatalf("competing registrations: got %v and %v, want one success and one ErrPasskeyLimit", first, second)
	}
}
