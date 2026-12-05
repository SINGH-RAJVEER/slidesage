package auth

import (
	"context"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/mldsa"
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
	"slices"
	"strings"
	"testing"
	"time"

	"github.com/go-webauthn/webauthn/protocol"
	"github.com/go-webauthn/webauthn/protocol/webauthncbor"
	"github.com/go-webauthn/webauthn/protocol/webauthncose"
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
	sign             func([]byte) ([]byte, error)
	credentialID     []byte
	userHandle       []byte
	signCount        uint32
	skipVerification bool
	corruptSignature bool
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

func (authenticator *softwareAuthenticator) register(t *testing.T, creation protocol.PublicKeyCredentialCreationOptions, supportedMLDSA webauthncose.COSEAlgorithmIdentifier) ([]byte, webauthncose.COSEAlgorithmIdentifier) {
	t.Helper()
	var algorithm webauthncose.COSEAlgorithmIdentifier
	for _, parameter := range creation.Parameters {
		if parameter.Type == protocol.PublicKeyCredentialType &&
			(parameter.Algorithm == webauthncose.AlgES256 || parameter.Algorithm == supportedMLDSA) {
			algorithm = parameter.Algorithm
			break
		}
	}
	var publicKey map[int]any
	switch algorithm {
	case webauthncose.AlgES256:
		key, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
		if err != nil {
			t.Fatal(err)
		}
		encoded, err := key.PublicKey.Bytes()
		if err != nil {
			t.Fatal(err)
		}
		publicKey = map[int]any{1: 2, 3: algorithm, -1: 1, -2: encoded[1:33], -3: encoded[33:65]}
		authenticator.sign = func(message []byte) ([]byte, error) {
			digest := sha256.Sum256(message)
			return ecdsa.SignASN1(rand.Reader, key, digest[:])
		}
	case webauthncose.AlgMLDSA44, webauthncose.AlgMLDSA65, webauthncose.AlgMLDSA87:
		parameters := map[webauthncose.COSEAlgorithmIdentifier]mldsa.Parameters{
			webauthncose.AlgMLDSA44: mldsa.MLDSA44(),
			webauthncose.AlgMLDSA65: mldsa.MLDSA65(),
			webauthncose.AlgMLDSA87: mldsa.MLDSA87(),
		}
		key, err := mldsa.GenerateKey(parameters[algorithm])
		if err != nil {
			t.Fatal(err)
		}
		publicKey = map[int]any{1: webauthncose.AKP, 3: algorithm, -1: key.PublicKey().Bytes()}
		authenticator.sign = func(message []byte) ([]byte, error) {
			return key.Sign(nil, message, &mldsa.Options{})
		}
	default:
		t.Fatal("registration offered no supported algorithm")
	}
	authenticator.credentialID = make([]byte, 32)
	_, _ = rand.Read(authenticator.credentialID)
	authenticator.userHandle = creation.User.ID.(protocol.URLEncodedBase64)
	coseKey, err := webauthncbor.Marshal(publicKey)
	if err != nil {
		t.Fatal(err)
	}
	rpHash := sha256.Sum256([]byte(creation.RelyingParty.ID))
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
			"clientDataJSON":    encode(clientData(t, "webauthn.create", creation.Challenge.String())),
			"attestationObject": encode(attestation),
		},
	})
	if err != nil {
		t.Fatal(err)
	}
	return response, algorithm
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
	signature, err := authenticator.sign(slices.Concat(authData, dataHash[:]))
	if err != nil {
		t.Fatal(err)
	}
	if authenticator.corruptSignature {
		signature[len(signature)-1] ^= 1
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
func passkeyTestService(t *testing.T, preferMLDSA bool) (*Service, *sql.DB) {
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
	service, err := NewService(Config{
		Database:            database,
		TrustedOrigins:      []string{"http://127.0.0.1:5173", testOrigin},
		WebAuthnPreferMLDSA: preferMLDSA,
	})
	if err != nil {
		t.Fatal(err)
	}
	return service, database
}

func TestPasskeyRegistrationAndSignIn(t *testing.T) {
	for _, testCase := range []struct {
		name           string
		preferMLDSA    bool
		supportedMLDSA webauthncose.COSEAlgorithmIdentifier
		wantAlgorithm  webauthncose.COSEAlgorithmIdentifier
	}{
		{"default", false, webauthncose.AlgMLDSA44, webauthncose.AlgES256},
		{"classical fallback", true, 0, webauthncose.AlgES256},
		{"ML-DSA-44", true, webauthncose.AlgMLDSA44, webauthncose.AlgMLDSA44},
		{"ML-DSA-65", true, webauthncose.AlgMLDSA65, webauthncose.AlgMLDSA65},
		{"ML-DSA-87", true, webauthncose.AlgMLDSA87, webauthncose.AlgMLDSA87},
	} {
		t.Run(testCase.name, func(t *testing.T) {
			testPasskeyRegistrationAndSignIn(t, testCase.preferMLDSA, testCase.supportedMLDSA, testCase.wantAlgorithm)
		})
	}
}

func testPasskeyRegistrationAndSignIn(t *testing.T, preferMLDSA bool, supportedMLDSA, wantAlgorithm webauthncose.COSEAlgorithmIdentifier) {
	t.Helper()
	service, database := passkeyTestService(t, preferMLDSA)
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
	wantParameters := webauthn.CredentialParametersDefault()
	if preferMLDSA {
		// The library's recommended list ends with a shorter classical list.
		wantParameters = slices.Concat(webauthn.CredentialParametersPQCRecommendedL3()[:3], wantParameters)
	}
	if !slices.Equal(creation.Parameters, wantParameters) {
		t.Fatalf("registration algorithms = %v, want %v", creation.Parameters, wantParameters)
	}
	registration, algorithm := authenticator.register(t, creation, supportedMLDSA)
	if algorithm != wantAlgorithm {
		t.Fatalf("registered algorithm = %v, want %v", algorithm, wantAlgorithm)
	}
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

	config := service.config
	config.WebAuthnPreferMLDSA = !preferMLDSA
	service, err = NewService(config)
	if err != nil {
		t.Fatal(err)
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

	challengeID, request, err = service.BeginPasskeySignIn(ctx)
	if err != nil {
		t.Fatal(err)
	}
	authenticator.corruptSignature = true
	if _, _, err := service.FinishPasskeySignIn(ctx, challengeID, authenticator.assert(t, "localhost", request.Challenge.String())); !errors.Is(err, ErrInvalidPasskey) {
		t.Fatalf("assertion with invalid signature: got %v, want ErrInvalidPasskey", err)
	}
	authenticator.corruptSignature = false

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
	service, database := passkeyTestService(t, false)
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
