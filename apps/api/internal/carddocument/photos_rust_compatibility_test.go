//go:build rustcompat

package carddocument

import (
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"image"
	"image/color"
	"image/png"
	"io"
	"mime/multipart"
	"net/http"
	"net/http/httptest"
	"os"
	"reflect"
	"strings"
	"testing"
	"time"

	"github.com/SINGH-RAJVEER/SlideSage/apps/api/internal/auth"
	"github.com/SINGH-RAJVEER/SlideSage/apps/api/internal/stockimages"
)

func photoOracle(t *testing.T) *currentOracle {
	t.Helper()
	o := newCurrentOracle(t)
	base := os.Getenv("TEST_UNSPLASH_API_BASE")
	if base == "" {
		t.Fatal("TEST_UNSPLASH_API_BASE is required")
	}
	identity, err := auth.NewService(auth.Config{Database: o.db, AuthSecret: os.Getenv("TEST_AUTH_SECRET"), CookieName: "slidesage_token"})
	if err != nil {
		t.Fatal(err)
	}
	store, err := NewFileBlobStore(os.Getenv("TEST_PRESENTATION_STORAGE_DIR"))
	if err != nil {
		t.Fatal(err)
	}
	mux := http.NewServeMux()
	RegisterRoutes(mux, Handler{DB: o.db, Store: store, Stock: []stockimages.Source{stockimages.NewUnsplash("rust-photo-fixture", base, []string{"images.unsplash.com"})}, Identity: identity.AuthenticatedUserID})
	server := httptest.NewServer(mux)
	t.Cleanup(server.Close)
	o.reference = server.URL
	return o
}
func TestPhotoSearchAndStockMatchRust(t *testing.T) {
	o := photoOracle(t)
	mutationCompare(t, o, "GET", "/images/search?q=office", "", "", 401)
	for _, tc := range []struct {
		query  string
		status int
	}{{"q=office", 200}, {"q=%20office%20", 200}, {"q=empty", 200}, {"q=missing", 200}, {"q=quota", 503}, {"q=bad-json", 503}, {"q=", 400}, {"q=" + strings.Repeat("a", 101), 400}, {"provider=other&q=office", 503}, {"provider=unsplash&q=office", 200}, {"q=office&q=quota", 200}} {
		mutationCompare(t, o, "GET", "/images/search?"+tc.query, o.token, "", tc.status)
	}
	path := "/presentations/" + o.id + "/assets/stock"
	body := `{"provider":"unsplash","photoId":"office","query":"  office <work> & people  "}`
	mutationCompare(t, o, "POST", path, "", body, 401)
	mutationCompare(t, o, "POST", path, o.otherToken, body, 404)
	mutationCompare(t, o, "POST", path, o.token, body, 409)
	o.exec(t, `UPDATE presentations SET slides_data='{"status":"ready"}' WHERE id=$1`, o.id)
	for _, tc := range []struct {
		body   string
		status int
	}{{`{}`, 400}, {`null`, 400}, {`[]`, 400}, {`{"provider":"other","photoId":"office"}`, 503}, {`{"provider":"unsplash","photoId":"missing"}`, 404}, {`{"provider":"unsplash","photoId":"bad/id"}`, 404}, {`{"provider":"unsplash","photoId":"wrong-id"}`, 404}, {`{"provider":"unsplash","photoId":"quota"}`, 503}, {`{"provider":"unsplash","photoId":"no-track"}`, 503}, {`{"provider":"unsplash","photoId":"bad-track"}`, 503}, {`{"provider":"unsplash","photoId":"track-fails"}`, 503}, {`{"provider":"unsplash","photoId":"bad-hotlink"}`, 500}, {body, 201}, {body + ` ignored trailing text`, 201}, {`{"PROVIDER":"unsplash","PHOTOID":"fallback","QUERY":"Fallback alt"}`, 201}} {
		mutationCompare(t, o, "POST", path, o.token, tc.body, tc.status)
	}
	var count int
	if err := o.db.QueryRow(`SELECT count(*) FROM card_assets WHERE presentation_id=$1`, o.id).Scan(&count); err != nil || count != 2 {
		t.Fatalf("recordedstock=%d err=%v", count, err)
	}
}

func uploadCall(t *testing.T, o *currentOracle, base, token string, data []byte, status int) map[string]any {
	t.Helper()
	var body bytes.Buffer
	form := multipart.NewWriter(&body)
	_ = form.WriteField("ignored", "value")
	part, err := form.CreateFormFile("file", "../../private.png")
	if err != nil {
		t.Fatal(err)
	}
	if _, err = part.Write(data); err != nil {
		t.Fatal(err)
	}
	if err = form.Close(); err != nil {
		t.Fatal(err)
	}
	request, err := http.NewRequest("POST", base+"/presentations/"+o.id+"/assets/upload", &body)
	if err != nil {
		t.Fatal(err)
	}
	request.Header.Set("Content-Type", form.FormDataContentType())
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
	if response.StatusCode != status || response.Header.Get("Cache-Control") != "private, no-store" {
		t.Fatalf("upload %s status=%d want=%d body=%s", base, response.StatusCode, status, raw)
	}
	var value map[string]any
	if err := json.Unmarshal(raw, &value); err != nil {
		t.Fatal(err)
	}
	return value
}
func TestPhotoUploadsPreserveStoredContentContract(t *testing.T) {
	o := photoOracle(t)
	for _, tc := range []struct {
		token  string
		status int
	}{{"", 401}, {o.otherToken, 404}, {o.token, 409}} {
		original := uploadCall(t, o, o.reference, tc.token, []byte("invalid"), tc.status)
		native := uploadCall(t, o, o.target, tc.token, []byte("invalid"), tc.status)
		if !reflect.DeepEqual(original, native) {
			t.Fatalf("Go=%v Rust=%v", original, native)
		}
	}
	o.exec(t, `UPDATE presentations SET slides_data='{"status":"ready"}' WHERE id=$1`, o.id)
	for _, data := range [][]byte{[]byte("<svg onload=alert(1)>"), {}, bytes.Repeat([]byte{'a'}, MaxSourceImageBytes+1)} {
		status := 422
		if len(data) > MaxSourceImageBytes {
			status = 400
		}
		original := uploadCall(t, o, o.reference, o.token, data, status)
		native := uploadCall(t, o, o.target, o.token, data, status)
		if !reflect.DeepEqual(original, native) {
			t.Fatalf("Go=%v Rust=%v", original, native)
		}
	}
	for _, opaque := range []bool{false, true} {
		pixels := image.NewNRGBA(image.Rect(0, 0, 50, 40))
		for y := 0; y < 40; y++ {
			for x := 0; x < 50; x++ {
				alpha := uint8(127)
				if opaque {
					alpha = 255
				}
				pixels.SetNRGBA(x, y, color.NRGBA{uint8(x * 5), uint8(y * 5), 100, alpha})
			}
		}
		var input bytes.Buffer
		if err := png.Encode(&input, pixels); err != nil {
			t.Fatal(err)
		}
		original := uploadCall(t, o, o.reference, o.token, input.Bytes(), 201)
		native := uploadCall(t, o, o.target, o.token, input.Bytes(), 201)
		t.Logf("opaque=%v codec_byte_identity=%v Go=%v Rust=%v", opaque, original["assetId"] == native["assetId"], original["assetId"], native["assetId"])
		for _, output := range []map[string]any{original, native} {
			id := output["assetId"].(string)
			asset := output["asset"].(map[string]any)
			if asset["width"] != float64(50) || asset["height"] != float64(40) || output["alt"] != "" || !reflect.DeepEqual(asset["source"], map[string]any{"type": "upload"}) {
				t.Fatal(output)
			}
			request, _ := http.NewRequest("GET", o.target+"/presentations/"+o.id+"/assets/"+id, nil)
			request.Header.Set("Authorization", "Bearer "+o.token)
			response, err := http.DefaultClient.Do(request)
			if err != nil {
				t.Fatal(err)
			}
			stored, err := io.ReadAll(response.Body)
			response.Body.Close()
			if err != nil {
				t.Fatal(err)
			}
			digest := sha256.Sum256(stored)
			if response.StatusCode != 200 || hex.EncodeToString(digest[:]) != id || len(stored) != int(asset["byteSize"].(float64)) {
				t.Fatalf("stored image does not match declared content address: %v status=%d", output, response.StatusCode)
			}
			decoded, _, err := image.Decode(bytes.NewReader(stored))
			if err != nil || decoded.Bounds().Dx() != 50 || decoded.Bounds().Dy() != 40 {
				t.Fatalf("normalized image dimensions %v err=%v", decoded, err)
			}
			if opaque && asset["mimeType"] != "image/jpeg" || !opaque && asset["mimeType"] != "image/png" {
				t.Fatal(output)
			}
		}
		retry := uploadCall(t, o, o.target, o.token, input.Bytes(), 201)
		if !reflect.DeepEqual(retry, native) {
			t.Fatalf("native image retry changed result %v %v", retry, native)
		}
	}
}
