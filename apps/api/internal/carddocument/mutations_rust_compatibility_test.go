//go:build rustcompat

package carddocument

import (
	"bytes"
	"context"
	"encoding/json"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"reflect"
	"strings"
	"testing"
	"time"

	"github.com/SINGH-RAJVEER/SlideSage/apps/api/internal/auth"
)

func mutationOracle(t *testing.T) *currentOracle {
	t.Helper()
	o := newCurrentOracle(t)
	converterURL := os.Getenv("CONVERTER_UNDER_TEST_URL")
	if converterURL == "" {
		t.Fatal("CONVERTER_UNDER_TEST_URL is required")
	}
	identity, err := auth.NewService(auth.Config{Database: o.db, AuthSecret: os.Getenv("TEST_AUTH_SECRET"), CookieName: "slidesage_token"})
	if err != nil {
		t.Fatal(err)
	}
	mux := http.NewServeMux()
	RegisterRoutes(mux, Handler{DB: o.db, Cache: o.store, Store: &memoryStore{}, Converter: NewConverter(converterURL, &http.Client{Timeout: 20 * time.Second}), Identity: identity.AuthenticatedUserID})
	server := httptest.NewServer(mux)
	t.Cleanup(server.Close)
	o.reference = server.URL
	return o
}

func mutationCall(t *testing.T, base, method, path, token, body string, status int) any {
	t.Helper()
	request, err := http.NewRequest(method, base+path, strings.NewReader(body))
	if err != nil {
		t.Fatal(err)
	}
	if token != "" {
		request.Header.Set("Authorization", "Bearer "+token)
	}
	response, err := (&http.Client{Timeout: 25 * time.Second}).Do(request)
	if err != nil {
		t.Fatal(err)
	}
	defer response.Body.Close()
	raw, err := io.ReadAll(response.Body)
	if err != nil {
		t.Fatal(err)
	}
	if response.StatusCode != status || response.Header.Get("Content-Type") != "application/json" || response.Header.Get("Cache-Control") != "private, no-store" || !bytes.HasSuffix(raw, []byte("\n")) {
		t.Fatalf("%s %s got=%d want=%d headers=%v body=%s", method, path, response.StatusCode, status, response.Header, raw)
	}
	decoder := json.NewDecoder(bytes.NewReader(raw))
	decoder.UseNumber()
	var output any
	if err := decoder.Decode(&output); err != nil {
		t.Fatal(err)
	}
	return output
}
func normalizeMutation(value any) any {
	if object, ok := value.(map[string]any); ok {
		if revision, ok := object["revision"].(map[string]any); ok {
			delete(revision, "createdAt")
		}
	}
	return value
}
func mutationCompare(t *testing.T, o *currentOracle, method, path, token, body string, status int) any {
	t.Helper()
	goValue := normalizeMutation(mutationCall(t, o.reference, method, path, token, body, status))
	rustValue := normalizeMutation(mutationCall(t, o.target, method, path, token, body, status))
	if !reflect.DeepEqual(goValue, rustValue) {
		t.Fatalf("Go=%v Rust=%v", goValue, rustValue)
	}
	return rustValue
}

func TestDocumentMutationsMatchRust(t *testing.T) {
	o := mutationOracle(t)
	path := "/presentations/" + o.id + "/document"
	for _, tc := range []struct {
		token, body string
		status      int
	}{{"", `{}`, 401}, {o.token, `{}`, 400}, {o.token, `{"baseRevision":1,"operationId":"bad","document":null}`, 400}, {o.otherToken, `{"baseRevision":1,"operationId":"mutation-operation-1","document":{}}`, 404}, {o.token, `{"baseRevision":1,"operationId":"mutation-operation-1","document":{}}`, 409}} {
		mutationCompare(t, o, "PUT", path, tc.token, tc.body, tc.status)
	}
	o.exec(t, `UPDATE presentations SET slides_data='{"status":"ready"}' WHERE id=$1`, o.id)
	// Use the converter's real curated deck, not an abbreviated fake schema.
	deck, err := NewConverter(os.Getenv("CONVERTER_UNDER_TEST_URL"), &http.Client{Timeout: 20 * time.Second}).template(context.Background(), "ocean-proposal")
	if err != nil {
		t.Fatal(err)
	}
	for _, sample := range deck.Assets {
		asset, err := RemoteAsset(o.id, sample.URL, sample.Width, sample.Height, sample.Source)
		if err != nil {
			t.Fatal(err)
		}
		tx, _ := o.db.Begin()
		if err := RecordAssetsTx(context.Background(), tx, []Asset{asset}); err != nil {
			t.Fatal(err)
		}
		if err := tx.Commit(); err != nil {
			t.Fatal(err)
		}
	}
	o.commit(t, 1, string(deck.Document))
	var document map[string]any
	if err := json.Unmarshal(deck.Document, &document); err != nil {
		t.Fatal(err)
	}
	document["title"] = "Edited <deck> & title"
	encoded, _ := json.Marshal(document)
	body, _ := json.Marshal(map[string]any{"baseRevision": 1, "operationId": "mutation-operation-1", "document": json.RawMessage(encoded)})
	reset := func() {
		o.exec(t, `DELETE FROM card_revisions WHERE presentation_id=$1 AND revision>1`, o.id)
		o.exec(t, `UPDATE presentations SET current_card_revision=1,revision=0,title='Cards',slides_data='{"status":"ready"}' WHERE id=$1`, o.id)
	}
	// Execute each implementation from the identical database state so a
	// duplicate written by Go cannot hide a missing Rust write.
	goValue := normalizeMutation(mutationCall(t, o.reference, "PUT", path, o.token, string(body), 200))
	reset()
	rustValue := normalizeMutation(mutationCall(t, o.target, "PUT", path, o.token, string(body), 200))
	if !reflect.DeepEqual(goValue, rustValue) {
		t.Fatalf("save Go=%v Rust=%v", goValue, rustValue)
	}
	var storedTitle, digest string
	var count, revision int
	if err := o.db.QueryRow(`SELECT p.title,p.current_card_revision,r.sha256,r.card_count FROM presentations p JOIN card_revisions r ON r.presentation_id=p.id AND r.revision=p.current_card_revision WHERE p.id=$1`, o.id).Scan(&storedTitle, &revision, &digest, &count); err != nil || storedTitle != document["title"] || revision != 2 || count < 1 || len(digest) != 64 {
		t.Fatalf("save state %q %d %q %d %v", storedTitle, revision, digest, count, err)
	}
	mutationCompare(t, o, "PUT", path, o.token, string(body), 200)
	stale := strings.Replace(string(body), "mutation-operation-1", "mutation-operation-2", 1)
	mutationCompare(t, o, "PUT", path, o.token, stale, 409)
	mutationCompare(t, o, "PUT", path, o.otherToken, string(body), 404)
	invalid := `{"baseRevision":2,"operationId":"mutation-invalid-01","document":{"schemaVersion":3}}`
	mutationCompare(t, o, "PUT", path, o.token, invalid, 422)
	for _, raw := range []string{`[]`, `null`, `{"baseRevision":"1","operationId":"mutation-operation-1","document":{}}`, `{"baseRevision":1,"operationId":"mutation-operation-1","document":{}} {}`} {
		mutationCompare(t, o, "PUT", path, o.token, raw, 400)
	}
}

func TestTemplateMutationsMatchRust(t *testing.T) {
	o := mutationOracle(t)
	path := "/templates/ocean-proposal/presentations"
	mutationCompare(t, o, "POST", path, "", `{}`, 401)
	for _, body := range []string{`{}`, `[]`, `null`, `{"operationId":3}`, `{"operationId":"short"}`} {
		mutationCompare(t, o, "POST", path, o.token, body, 400)
	}
	mutationCompare(t, o, "POST", "/templates/unknown/presentations", o.token, `{"operationId":"template-mutation-1"}`, 404)
	body := `{"operationId":"template-mutation-1"}`
	goValue := mutationCall(t, o.reference, "POST", path, o.token, body, 201)
	id := goValue.(map[string]any)["presentationId"].(string)
	o.exec(t, `DELETE FROM presentations WHERE id=$1`, id)
	rustValue := mutationCall(t, o.target, "POST", path, o.token, body, 201)
	if !reflect.DeepEqual(goValue, rustValue) {
		t.Fatalf("template Go=%v Rust=%v", goValue, rustValue)
	}
	mutationCompare(t, o, "POST", path, o.token, body+` trailing text`, 201)
	var count int
	if err := o.db.QueryRow(`SELECT count(*) FROM card_revisions WHERE presentation_id=$1`, id).Scan(&count); err != nil || count != 1 {
		t.Fatalf("template revision count=%d err=%v", count, err)
	}
	var assets int
	if err := o.db.QueryRow(`SELECT count(*) FROM card_assets WHERE presentation_id=$1`, id).Scan(&assets); err != nil || assets < 1 {
		t.Fatalf("template assets=%d err=%v", assets, err)
	}
	preparePath := "/presentations/" + o.id + "/templates/ocean-proposal"
	mutationCompare(t, o, "POST", preparePath, o.otherToken, "", 404)
	mutationCompare(t, o, "POST", preparePath, o.token, "", 409)
	o.exec(t, `UPDATE presentations SET slides_data='{"status":"ready"}' WHERE id=$1`, o.id)
	original := mutationCall(t, o.reference, "POST", preparePath, o.token, "", 200)
	o.exec(t, `DELETE FROM card_assets WHERE presentation_id=$1`, o.id)
	replacement := mutationCall(t, o.target, "POST", preparePath, o.token, "", 200)
	if !reflect.DeepEqual(original, replacement) {
		t.Fatalf("prepared Go=%v Rust=%v", original, replacement)
	}
	if err := o.db.QueryRow(`SELECT count(*) FROM card_revisions WHERE presentation_id=$1`, o.id).Scan(&count); err != nil || count != 0 {
		t.Fatalf("prepare changed revisions %d %v", count, err)
	}
}
