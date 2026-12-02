//go:build rustcompat

package ai

import (
	"bufio"
	"bytes"
	"database/sql"
	"encoding/base64"
	"encoding/json"
	"io"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"os/exec"
	"reflect"
	"strconv"
	"strings"
	"testing"
	"time"

	"github.com/SINGH-RAJVEER/SlideSage/apps/api/internal/auth"
	"github.com/google/uuid"
	_ "github.com/jackc/pgx/v5/stdlib"
)

type aiFixtureTransport struct {
	base      *url.URL
	transport http.RoundTripper
}

func (f aiFixtureTransport) RoundTrip(request *http.Request) (*http.Response, error) {
	path := map[string]string{"api.openai.com": "/openai", "generativelanguage.googleapis.com": "/google", "api.anthropic.com": "/anthropic"}[request.URL.Host]
	if path == "" {
		return f.transport.RoundTrip(request)
	}
	copy := request.Clone(request.Context())
	endpoint := *request.URL
	endpoint.Scheme, endpoint.Host, endpoint.Path = f.base.Scheme, f.base.Host, path
	copy.URL = &endpoint
	return f.transport.RoundTrip(copy)
}

func TestAIConnectionsMatchRust(t *testing.T) {
	if os.Getenv("TEST_RUST_DISPOSABLE_DATABASE") != "true" {
		t.Fatal("requires disposable database")
	}
	binary := os.Getenv("RUST_AI_COMPAT_BIN")
	if binary == "" {
		t.Fatal("RUST_AI_COMPAT_BIN is required")
	}
	t.Setenv("BYOK_ENCRYPTION_KEY_CURRENT_VERSION", "2")
	t.Setenv("BYOK_ENCRYPTION_KEY", base64.StdEncoding.EncodeToString(make([]byte, 32)))
	t.Setenv("BYOK_ENCRYPTION_KEY_V2", base64.StdEncoding.EncodeToString(bytes.Repeat([]byte{1}, 32)))
	fixture := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		key := r.Header.Get("Authorization")
		if key == "" {
			key = r.Header.Get("x-goog-api-key")
		}
		if key == "" {
			key = r.Header.Get("x-api-key")
		}
		switch {
		case strings.Contains(key, "rejected"):
			w.WriteHeader(401)
			return
		case strings.Contains(key, "unavailable"):
			w.WriteHeader(503)
			return
		case strings.Contains(key, "invalidjson"):
			io.WriteString(w, `{"broken":`)
			return
		case strings.Contains(key, "emptylist"):
			io.WriteString(w, `{}`)
			return
		case strings.Contains(key, "oversized"):
			w.Header().Set("Content-Length", "1048577")
			w.WriteHeader(200)
			return
		}
		w.Header().Set("Content-Type", "application/json")
		switch r.URL.Path {
		case "/openai":
			if strings.Contains(key, "ties-key") {
				data := make([]map[string]any, 200)
				for index := range data {
					data[index] = map[string]any{"id": "gpt-5-tie-" + strconv.Itoa(index), "created": index * 73 % 19}
				}
				_ = json.NewEncoder(w).Encode(map[string]any{"data": data})
				return
			}
			io.WriteString(w, `{"data":[{"id":"gpt-4o","created":1},{"id":"gpt-5","created":5},{"id":"models/gpt-5","created":4},{"id":"gpt-5-audio","created":9},{"id":"text-embedding-3-small","created":10},{"id":"o3-mini","created":2},{"id":"bad\nmodel","created":99}]}`)
		case "/google":
			if r.URL.Query().Get("pageToken") == "next + token" {
				io.WriteString(w, `{"models":[{"name":"models/gemini-second","supportedGenerationMethods":["generateContent"]}]}`)
			} else {
				io.WriteString(w, `{"models":[{"name":"models/gemini-test","displayName":"Gemini test","description":"A catalog model","supportedGenerationMethods":["generateContent"]},{"name":"models/embedding","supportedGenerationMethods":["embedContent"]}],"nextPageToken":"next + token"}`)
			}
		case "/anthropic":
			if r.URL.Query().Get("after_id") == "claude-one" {
				io.WriteString(w, `{"data":[{"id":"claude-two","display_name":"Claude two","capabilities":{"structured_outputs":{"supported":true}}}]}`)
			} else {
				io.WriteString(w, `{"data":[{"id":"claude-one","display_name":"Claude one","capabilities":{"structured_outputs":{"supported":true}}},{"id":"claude-old","capabilities":{"structured_outputs":{"supported":false}}}],"has_more":true,"last_id":"claude-one"}`)
			}
		default:
			w.WriteHeader(404)
		}
	}))
	defer fixture.Close()
	base, _ := url.Parse(fixture.URL)
	originalTransport := http.DefaultTransport
	http.DefaultTransport = aiFixtureTransport{base, originalTransport}
	t.Cleanup(func() { http.DefaultTransport = originalTransport })
	db, err := sql.Open("pgx", os.Getenv("TEST_DATABASE_URL"))
	if err != nil {
		t.Fatal(err)
	}
	defer db.Close()
	users := []string{"ai-go-" + uuid.NewString(), "ai-rust-" + uuid.NewString()}
	for _, user := range users {
		if _, err := db.Exec(`INSERT INTO users(id,name,email,balance_millis) VALUES($1,'AI oracle',$1||'@test.invalid',50001)`, user); err != nil {
			t.Fatal(err)
		}
	}
	t.Cleanup(func() {
		for _, user := range users {
			if _, err := db.Exec(`DELETE FROM users WHERE id=$1`, user); err != nil {
				t.Error(err)
			}
		}
	})
	identity, err := auth.NewService(auth.Config{Database: db, AuthSecret: os.Getenv("TEST_AUTH_SECRET"), CookieName: "slidesage_token"})
	if err != nil {
		t.Fatal(err)
	}
	tokens := make([]string, 2)
	for i, user := range users {
		tokens[i], err = identity.GenerateJWT(user, "", time.Hour)
		if err != nil {
			t.Fatal(err)
		}
	}
	mux := http.NewServeMux()
	RegisterRoutes(mux, ConnectionService{DB: db}, identity.AuthenticatedUserID)
	reference := httptest.NewServer(mux)
	defer reference.Close()
	command := exec.Command(binary)
	command.Env = append(os.Environ(), "DATABASE_URL="+os.Getenv("TEST_DATABASE_URL"), "AUTH_SECRET="+os.Getenv("TEST_AUTH_SECRET"), "TEST_PROVIDER_BASE_URL="+fixture.URL)
	stdout, err := command.StdoutPipe()
	if err != nil {
		t.Fatal(err)
	}
	command.Stderr = os.Stderr
	if err := command.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = command.Process.Kill(); _ = command.Wait() })
	scanner := bufio.NewScanner(stdout)
	started := make(chan bool, 1)
	go func() { started <- scanner.Scan() }()
	select {
	case ok := <-started:
		if !ok {
			t.Fatal("Rust AI fixture did not start")
		}
	case <-time.After(20 * time.Second):
		t.Fatal("Rust AI fixture startup timed out")
	}
	bases := []string{reference.URL, scanner.Text()}
	call := func(index int, method, path, body string, authorized bool) (int, any) {
		t.Helper()
		request, err := http.NewRequest(method, bases[index]+path, strings.NewReader(body))
		if err != nil {
			t.Fatal(err)
		}
		if authorized {
			request.Header.Set("Authorization", "Bearer "+tokens[index])
		}
		response, err := (&http.Client{Timeout: 20 * time.Second}).Do(request)
		if err != nil {
			t.Fatal(err)
		}
		defer response.Body.Close()
		raw, err := io.ReadAll(response.Body)
		if err != nil {
			t.Fatal(err)
		}
		if response.StatusCode == 204 {
			if len(raw) != 0 {
				t.Fatal(string(raw))
			}
			return 204, nil
		}
		if response.Header.Get("Content-Type") != "application/json; charset=utf-8" || !bytes.HasSuffix(raw, []byte("\n")) {
			t.Fatalf("headers=%v body=%q", response.Header, raw)
		}
		var value any
		if err := json.Unmarshal(raw, &value); err != nil {
			t.Fatal(err, string(raw))
		}
		var scrub func(any)
		scrub = func(value any) {
			switch value := value.(type) {
			case map[string]any:
				delete(value, "validatedAt")
				delete(value, "lastUsedAt")
				for _, item := range value {
					scrub(item)
				}
			case []any:
				for _, item := range value {
					scrub(item)
				}
			}
		}
		scrub(value)
		return response.StatusCode, value
	}
	compare := func(method, path, body string, status int) any {
		t.Helper()
		a, av := call(0, method, path, body, true)
		b, bv := call(1, method, path, body, true)
		if a != status || b != status || !reflect.DeepEqual(av, bv) {
			t.Fatalf("%s %s %s: Go %d %#v Rust %d %#v want %d", method, path, body, a, av, b, bv, status)
		}
		return bv
	}
	for _, path := range []string{"/ai/config", "/ai/connections", "/ai/connections/openai", "/ai/connections/openai/enabled", "/ai/selection"} {
		method := "PUT"
		if path == "/ai/config" {
			method = "GET"
		}
		if path == "/ai/connections" {
			method = "POST"
		}
		for i := range bases {
			status, _ := call(i, method, path, `{}`, false)
			if status != 401 {
				t.Fatal(status)
			}
		}
	}
	compare("GET", "/ai/config", "", 200)
	for _, body := range []string{`{`, `[]`, `{"provider":"openai","apiKey":"valid-key","extra":1}`, `{"provider":9}`, `{"provider":"openai","apiKey":true}`, `{}`} {
		compare("POST", "/ai/connections", body, 400)
	}
	compare("POST", "/ai/connections", `{"provider":"openai","apiKey":"short"}`, 400)
	for _, key := range []string{"rejected-key", "unavailable-key", "invalidjson-key", "emptylist-key", "oversized-key"} {
		status := 502
		if key == "rejected-key" {
			status = 403
		}
		if key == "emptylist-key" {
			status = 422
		}
		compare("POST", "/ai/connections", `{"provider":"openai","apiKey":"`+key+`"}`, status)
	}
	for _, user := range users {
		if _, err := db.Exec(`UPDATE users SET balance_millis=50000 WHERE id=$1`, user); err != nil {
			t.Fatal(err)
		}
	}
	compare("POST", "/ai/connections", `{"provider":"openai","apiKey":"valid-key"}`, 403)
	for _, user := range users {
		if _, err := db.Exec(`UPDATE users SET balance_millis=50001 WHERE id=$1`, user); err != nil {
			t.Fatal(err)
		}
	}
	for _, provider := range []string{"openai", "google", "anthropic"} {
		compare("POST", "/ai/connections", `{"provider":"`+provider+`","apiKey":"  valid-key  "}`, 201)
	}
	// Rust ciphertext must be readable by Go and use the same AAD and key version.
	for _, user := range users {
		connections, err := (ConnectionService{DB: db}).List(t.Context(), user)
		if err != nil {
			t.Fatal(err)
		}
		for _, connection := range connections {
			key, err := DecryptAPIKey(user, Provider(connection.Provider), EncryptedCredential{connection.EncryptedAPIKey, connection.EncryptionIV, connection.EncryptionKeyVersion, connection.KeyLastFour})
			if err != nil || key != "valid-key" {
				t.Fatal("cross-language decrypt", key, err)
			}
		}
	}
	compare("GET", "/ai/config", "", 200)
	compare("PUT", "/ai/connections/openai/enabled", `{"enabled":false}`, 200)
	compare("GET", "/ai/config", "", 200)
	compare("PUT", "/ai/connections/openai/enabled", `null`, 200)
	compare("PUT", "/ai/connections/openai/enabled", `{"enabled":true,"ENABLED":null}`, 200)
	compare("PUT", "/ai/connections/nope/enabled", `{`, 400)
	compare("PUT", "/ai/connections/openai/enabled", `{"enabled":"true"}`, 400)
	compare("PUT", "/ai/selection", `{"provider":"google","model":"gemini-second"}`, 200)
	compare("PUT", "/ai/selection", `{"provider":"google","model":"missing"}`, 400)
	compare("GET", "/ai/config", "", 200)
	compare("PUT", "/ai/connections/google", `{"provider":"anthropic","apiKey":"replacement-key"}`, 200)
	// Seed a Go-encrypted key in both users; Rust reads the same stored format.
	t.Setenv("BYOK_ENCRYPTION_KEY_CURRENT_VERSION", "1")
	for _, user := range users {
		credential, err := EncryptAPIKey(user, OpenAI, "rejected-key")
		if err != nil {
			t.Fatal(err)
		}
		if _, err := db.Exec(`UPDATE ai_provider_connections SET encrypted_api_key=$2,encryption_iv=$3,encryption_key_version=$4 WHERE user_id=$1 AND provider='openai'`, user, credential.EncryptedAPIKey, credential.EncryptionIV, credential.EncryptionKeyVersion); err != nil {
			t.Fatal(err)
		}
	}
	t.Setenv("BYOK_ENCRYPTION_KEY_CURRENT_VERSION", "2")
	compare("GET", "/ai/config", "", 200)
	for _, user := range users {
		var status string
		if err := db.QueryRow(`SELECT status FROM ai_provider_connections WHERE user_id=$1 AND provider='openai'`, user).Scan(&status); err != nil || status != "invalid" {
			t.Fatal(status, err)
		}
	}
	compare("DELETE", "/ai/connections/google", "", 204)
	compare("GET", "/ai/config", "", 200)
	compare("DELETE", "/ai/connections/google", "", 204)
	compare("PUT", "/ai/connections/google/enabled", `{"enabled":true}`, 400)
	compare("PUT", "/ai/selection", `{"provider":"google","model":"gemini-test"}`, 400)
	compare("DELETE", "/ai/connections/unknown", "", 400)
	compare("PUT", "/ai/connections/openai", `{"apiKey":"ties-key"}`, 200)
	compare("GET", "/ai/config", "", 200)
}
