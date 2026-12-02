//go:build rustcompat

package billing

import (
	"bufio"
	"bytes"
	"crypto/hmac"
	"crypto/sha256"
	"database/sql"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"reflect"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/SINGH-RAJVEER/SlideSage/apps/api/internal/auth"
)

// Real handler/service assertions exercise independent Go and Rust identities.
// Both call this private deterministic HTTP provider rather than Razorpay.
func TestPaymentsMatchRust(t *testing.T) {
	if os.Getenv("TEST_RUST_DISPOSABLE_DATABASE") != "true" {
		t.Fatal("TEST_RUST_DISPOSABLE_DATABASE=true is required")
	}
	binary := os.Getenv("RUST_PAYMENTS_COMPAT_BIN")
	if binary == "" {
		t.Fatal("RUST_PAYMENTS_COMPAT_BIN is required")
	}
	database, err := sql.Open("pgx", os.Getenv("TEST_DATABASE_URL"))
	if err != nil {
		t.Fatal(err)
	}
	defer database.Close()
	cookie := os.Getenv("TEST_COOKIE_NAME")
	if cookie == "" {
		cookie = "slidesage_token"
	}
	identity, err := auth.NewService(auth.Config{Database: database, AuthSecret: os.Getenv("TEST_AUTH_SECRET"), CookieName: cookie})
	if err != nil {
		t.Fatal(err)
	}
	fixture := "payment-compat-" + time.Now().UTC().Format("20060102150405.000000000")
	userIDs := []string{fixture + "-go", fixture + "-rust", fixture + "-other"}
	for _, userID := range userIDs {
		if _, err := database.Exec(`INSERT INTO users (id,name,email) VALUES ($1,'Payment fixture',$2)`, userID, userID+"@example.test"); err != nil {
			t.Fatal(err)
		}
	}
	defer func() {
		for _, userID := range userIDs {
			if _, err := database.Exec(`DELETE FROM users WHERE id=$1`, userID); err != nil {
				t.Errorf("remove payment fixture: %v", err)
			}
		}
	}()

	var providerMu sync.Mutex
	providerOrders := map[string]int{}
	providerPayments := map[string]map[string]any{}
	orderMode := ""
	providerRequests := 0
	provider := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		providerMu.Lock()
		defer providerMu.Unlock()
		providerRequests++
		key, secret, ok := r.BasicAuth()
		if !ok || key != "test_razorpay_key" || secret != "test_razorpay_secret" || r.Header.Get("Accept") != "application/json" {
			t.Errorf("incorrect provider authentication or Accept header")
			w.WriteHeader(401)
			return
		}
		if r.Method == "POST" && r.URL.Path == "/orders" {
			if r.Header.Get("Content-Type") != "application/json" {
				t.Errorf("provider order content-type=%q", r.Header.Get("Content-Type"))
			}
			var input struct {
				Amount            int `json:"amount"`
				Currency, Receipt string
				Notes             map[string]string
				PartialPayment    bool `json:"partial_payment"`
			}
			if err := json.NewDecoder(r.Body).Decode(&input); err != nil {
				t.Error(err)
				w.WriteHeader(400)
				return
			}
			if input.Currency != "INR" || len(input.Receipt) != 37 || !strings.HasPrefix(input.Receipt, "rcpt_") || input.PartialPayment || input.Notes["tokens"] == "" || input.Notes["pack"] == "" {
				t.Errorf("invalid order payload: %#v", input)
			}
			providerOrders[input.Notes["userId"]]++
			id := fmt.Sprintf("order_%s_%d", input.Notes["userId"], providerOrders[input.Notes["userId"]])
			output := map[string]any{"id": id, "entity": "order", "amount": input.Amount, "amount_due": input.Amount, "amount_paid": 0, "currency": "INR", "receipt": input.Receipt, "status": "created", "partial_payment": false}
			switch orderMode {
			case "status":
				w.WriteHeader(502)
				return
			case "malformed":
				_, _ = w.Write([]byte(`{"id":`))
				return
			case "amount":
				output["amount"] = input.Amount + 1
			case "currency":
				output["currency"] = "USD"
			case "receipt":
				output["receipt"] = "wrong"
			case "due":
				output["amount_due"] = 0
			case "paid":
				output["amount_paid"] = 1
			case "partial":
				output["partial_payment"] = true
			case "entity":
				output["entity"] = "payment"
			case "created":
				output["status"] = "paid"
			case "id":
				output["id"] = ""
			}
			_ = json.NewEncoder(w).Encode(output)
			if orderMode == "trailing" {
				_, _ = w.Write([]byte(` {"ignored":true}`))
			}
			return
		}
		if r.Method == "GET" && strings.HasPrefix(r.URL.Path, "/payments/") {
			payment := providerPayments[strings.TrimPrefix(r.URL.Path, "/payments/")]
			if payment == nil {
				w.WriteHeader(404)
				return
			}
			if status, ok := payment["_http_status"].(int); ok {
				w.WriteHeader(status)
				return
			}
			_ = json.NewEncoder(w).Encode(payment)
			return
		}
		w.WriteHeader(404)
	}))
	defer provider.Close()
	razorpay := &RazorpayClient{KeyID: "test_razorpay_key", KeySecret: "test_razorpay_secret", WebhookSecret: "test_razorpay_webhook_secret", BaseURL: provider.URL}
	mux := http.NewServeMux()
	RegisterRoutes(mux, PaymentService{DB: database}, razorpay, identity.AuthenticatedUserID)
	goServer := httptest.NewServer(mux)
	defer goServer.Close()
	process := exec.Command(binary)
	process.Env = append(os.Environ(), "TEST_PROVIDER_BASE_URL="+provider.URL)
	var stderr bytes.Buffer
	process.Stderr = &stderr
	stdout, err := process.StdoutPipe()
	if err != nil {
		t.Fatal(err)
	}
	if err := process.Start(); err != nil {
		t.Fatal(err)
	}
	defer func() { _ = process.Process.Kill(); _ = process.Wait() }()
	ready := make(chan string, 1)
	go func() {
		scanner := bufio.NewScanner(stdout)
		if scanner.Scan() {
			ready <- scanner.Text()
		} else {
			ready <- ""
		}
	}()
	var rustURL string
	select {
	case rustURL = <-ready:
	case <-time.After(20 * time.Second):
		t.Fatal("Rust payment fixture did not start")
	}
	if !strings.HasPrefix(rustURL, "http://127.0.0.1:") {
		t.Fatalf("Rust fixture URL=%q stderr=%s", rustURL, stderr.String())
	}
	client := &http.Client{Timeout: 20 * time.Second}
	type implementation struct{ name, url, userID, token string }
	var implementations []implementation
	for i, base := range []string{goServer.URL, rustURL} {
		token, err := identity.GenerateJWT(userIDs[i], "", time.Hour)
		if err != nil {
			t.Fatal(err)
		}
		implementations = append(implementations, implementation{[]string{"Go", "Rust"}[i], base, userIDs[i], token})
	}
	sign := func(secret string, raw []byte) string {
		mac := hmac.New(sha256.New, []byte(secret))
		_, _ = mac.Write(raw)
		return hex.EncodeToString(mac.Sum(nil))
	}
	errorBody := func(message string) map[string]any {
		return map[string]any{"error": map[string]any{"message": message}}
	}
	call := func(t *testing.T, impl implementation, path string, raw []byte, authenticated bool, signature string, wantStatus int, want any) map[string]any {
		t.Helper()
		request, err := http.NewRequest("POST", impl.url+path, bytes.NewReader(raw))
		if err != nil {
			t.Fatal(err)
		}
		if authenticated {
			request.Header.Set("Authorization", "Bearer "+impl.token)
		}
		if signature != "" {
			request.Header.Set("X-Razorpay-Signature", signature)
		}
		response, err := client.Do(request)
		if err != nil {
			t.Fatal(err)
		}
		body, err := io.ReadAll(response.Body)
		response.Body.Close()
		if err != nil {
			t.Fatal(err)
		}
		if response.StatusCode != wantStatus {
			t.Fatalf("%s %s status=%d want=%d body=%s", impl.name, path, response.StatusCode, wantStatus, body)
		}
		if response.Header.Get("Content-Type") != "application/json; charset=utf-8" || len(body) == 0 || body[len(body)-1] != '\n' {
			t.Fatalf("%s wrong response framing type=%q body=%q", impl.name, response.Header.Get("Content-Type"), body)
		}
		var output map[string]any
		if err := json.Unmarshal(body, &output); err != nil {
			t.Fatal(err)
		}
		if want != nil {
			encoded, _ := json.Marshal(want)
			var normalized any
			if err := json.Unmarshal(encoded, &normalized); err != nil {
				t.Fatal(err)
			}
			if !reflect.DeepEqual(output, normalized) {
				t.Fatalf("%s %s body=%s want=%s", impl.name, path, body, encoded)
			}
		}
		return output
	}

	for _, tc := range []struct {
		name, path, body, message string
		status                    int
		auth                      bool
	}{
		{"checkout auth first", "checkout", "broken", "Unauthorized", 401, false},
		{"verify auth first", "verify", "broken", "Unauthorized", 401, false},
		{"malformed", "checkout", "{", "Invalid request body", 400, true},
		{"unknown", "checkout", `{"pack":"starter","extra":true}`, "Invalid request body", 400, true},
		{"float quantity", "checkout", `{"pack":"custom","quantity":25.0}`, "Invalid request body", 400, true},
		{"null", "checkout", "null", "Invalid pack", 400, true},
		{"array", "checkout", "[]", "Invalid request body", 400, true},
		{"invalid pack", "checkout", `{"pack":"Starter"}`, "Invalid pack", 400, true},
		{"custom missing", "checkout", `{"pack":"custom"}`, "Custom quantity must be 25-10000", 400, true},
		{"custom low", "checkout", `{"pack":"custom","quantity":24}`, "Custom quantity must be 25-10000", 400, true},
		{"custom high", "checkout", `{"pack":"custom","quantity":10001}`, "Custom quantity must be 25-10000", 400, true},
		{"trailing JSON", "checkout", `{"pack":"starter"} {}`, "Invalid request body", 400, true},
		{"oversized", "checkout", strings.Repeat(" ", 32*1024+1), "Invalid request body", 413, true},
		{"oversized valid prefix", "checkout", `{"pack":"starter"}` + strings.Repeat(" ", 32*1024), "Invalid request body", 413, true},
		{"missing details", "verify", `{}`, "Missing payment details", 400, true},
		{"verify unknown", "verify", `{"extra":true}`, "Invalid request body", 400, true},
		{"invalid signature", "verify", `{"razorpay_order_id":"order_x","razorpay_payment_id":"pay_test123","razorpay_signature":"bad"}`, "Invalid payment signature", 400, true},
	} {
		t.Run(tc.name, func(t *testing.T) {
			for _, impl := range implementations {
				call(t, impl, "/billing/"+tc.path, []byte(tc.body), tc.auth, "", tc.status, errorBody(tc.message))
			}
		})
	}
	for _, tc := range []struct {
		pack                     string
		quantity, amount, tokens int
	}{
		{"starter", 0, 5000, 25}, {"pro", 0, 45000, 250}, {"premium", 0, 100000, 625}, {"custom", 25, 5000, 25}, {"custom", 249, 49800, 249}, {"custom", 250, 45000, 250}, {"custom", 624, 112320, 624}, {"custom", 625, 100000, 625}, {"custom", 10000, 1600000, 10000},
	} {
		t.Run(fmt.Sprintf("checkout %s %d", tc.pack, tc.quantity), func(t *testing.T) {
			for _, impl := range implementations {
				body, _ := json.Marshal(map[string]any{"pack": tc.pack, "quantity": tc.quantity})
				output := call(t, impl, "/billing/checkout", body, true, "", 200, nil)
				orderID, _ := output["orderId"].(string)
				if !strings.HasPrefix(orderID, "order_"+impl.userID+"_") {
					t.Fatalf("%s order ID=%q", impl.name, orderID)
				}
				want := map[string]any{"orderId": orderID, "amount": float64(tc.amount), "tokens": float64(tc.tokens), "currency": "INR", "keyId": "test_razorpay_key"}
				if !reflect.DeepEqual(output, want) {
					t.Fatalf("%s checkout=%#v want=%#v", impl.name, output, want)
				}
				var amount int
				var tokens int64
				var status string
				if err := database.QueryRow(`SELECT amount_paise,tokens_granted_millis,status FROM payments WHERE razorpay_order_id=$1 AND user_id=$2`, orderID, impl.userID).Scan(&amount, &tokens, &status); err != nil {
					t.Fatal(err)
				}
				if amount != tc.amount || tokens != int64(tc.tokens)*1000 || status != "created" {
					t.Fatalf("%s persisted order=%d %d %q", impl.name, amount, tokens, status)
				}
			}
		})
	}
	for _, mode := range []string{"status", "malformed", "amount", "currency", "receipt", "due", "paid", "partial", "entity", "created", "id"} {
		t.Run("provider rejects "+mode, func(t *testing.T) {
			providerMu.Lock()
			orderMode = mode
			providerMu.Unlock()
			defer func() { providerMu.Lock(); orderMode = ""; providerMu.Unlock() }()
			for _, impl := range implementations {
				call(t, impl, "/billing/checkout", []byte(`{"pack":"starter"}`), true, "", 500, errorBody("Failed to create order"))
			}
		})
	}
	t.Run("case-insensitive repeated null fields and provider trailing values", func(t *testing.T) {
		providerMu.Lock()
		orderMode = "trailing"
		providerMu.Unlock()
		defer func() { providerMu.Lock(); orderMode = ""; providerMu.Unlock() }()
		for _, impl := range implementations {
			call(t, impl, "/billing/checkout", []byte(`{"PACK":"starter","pack":null,"quantity":100,"quantity":null}`), true, "", 200, nil)
		}
	})

	seed := func(t *testing.T, impl implementation, suffix string, paid bool, linked string, amount int, tokens int64) string {
		t.Helper()
		orderID := "order_" + impl.userID + "_" + suffix
		status := "created"
		if paid {
			status = "paid"
		}
		var payment any
		if linked != "" {
			payment = linked
		}
		if _, err := database.Exec(`INSERT INTO payments (id,user_id,razorpay_order_id,razorpay_payment_id,amount_paise,tokens_granted_millis,status) VALUES ($1,$2,$1,$3,$4,$5,$6)`, orderID, impl.userID, payment, amount, tokens, status); err != nil {
			t.Fatal(err)
		}
		return orderID
	}
	verification := func(orderID, paymentID string) []byte {
		signature := sign(razorpay.KeySecret, []byte(orderID+"|"+paymentID))
		body, _ := json.Marshal(map[string]string{"razorpay_order_id": orderID, "razorpay_payment_id": paymentID, "razorpay_signature": signature})
		return body
	}
	captured := func(orderID, paymentID string, amount int) map[string]any {
		return map[string]any{"id": paymentID, "order_id": orderID, "amount": amount, "currency": "INR", "status": "captured", "entity": "payment", "captured": true}
	}
	webhook := func(payment map[string]any) []byte {
		raw, _ := json.Marshal(map[string]any{"event": "payment.captured", "payload": map[string]any{"payment": map[string]any{"entity": payment}}})
		return raw
	}
	assertBalance := func(t *testing.T, impl implementation, want int64) {
		t.Helper()
		var got int64
		if err := database.QueryRow(`SELECT balance_millis FROM users WHERE id=$1`, impl.userID).Scan(&got); err != nil {
			t.Fatal(err)
		}
		if got != want {
			t.Fatalf("%s balance=%d want=%d", impl.name, got, want)
		}
	}
	t.Run("verification lookup and provider validation", func(t *testing.T) {
		for n, tc := range []struct {
			name, mode, message string
			status              int
		}{
			{"not found", "notfound", "Order not found", 404},
			{"wrong owner", "owner", "Unauthorized", 403},
			{"paid conflict", "conflict", "Payment is already linked differently", 409},
			{"invalid payment ID", "id", "Payment verification failed", 500},
			{"provider failure", "status", "Payment verification failed", 500},
			{"provider currency", "currency", "Payment details do not match order", 400},
			{"provider uncaptured", "captured", "Payment details do not match order", 400},
			{"provider mismatched ID", "payment_id", "Payment details do not match order", 400},
			{"provider mismatched order", "order_id", "Payment details do not match order", 400},
			{"provider mismatched amount", "amount", "Payment details do not match order", 400},
		} {
			t.Run(tc.name, func(t *testing.T) {
				for i, impl := range implementations {
					paymentID := fmt.Sprintf("pay_validation%d%d", n, i)
					orderID := "order_missing_" + impl.userID
					if tc.mode != "notfound" {
						owner := impl
						if tc.mode == "owner" {
							owner.userID = userIDs[2]
						}
						linked := ""
						if tc.mode == "conflict" {
							linked = fmt.Sprintf("pay_different%d%d", n, i)
						}
						orderID = seed(t, owner, fmt.Sprintf("verify%d%d", n, i), tc.mode == "conflict", linked, 5000, 25000)
					}
					if tc.mode == "id" {
						paymentID = "bad/payment"
					}
					payment := captured(orderID, paymentID, 5000)
					switch tc.mode {
					case "status":
						payment["_http_status"] = 503
					case "currency":
						payment["currency"] = "USD"
					case "captured":
						payment["captured"] = false
					case "payment_id":
						payment["id"] = "pay_another"
					case "order_id":
						payment["order_id"] = "order_another"
					case "amount":
						payment["amount"] = 5001
					}
					providerMu.Lock()
					providerPayments[paymentID] = payment
					providerMu.Unlock()
					call(t, impl, "/billing/verify", verification(orderID, paymentID), true, "", tc.status, errorBody(tc.message))
					assertBalance(t, impl, 50000)
				}
			})
		}
	})
	t.Run("verify capture credits exactly once and paid replay skips provider", func(t *testing.T) {
		for i, impl := range implementations {
			paymentID := fmt.Sprintf("pay_success%d", i)
			orderID := seed(t, impl, "success", false, "", 5000, 25000)
			providerMu.Lock()
			providerPayments[paymentID] = captured(orderID, paymentID, 5000)
			providerMu.Unlock()
			want := map[string]any{"success": true, "tokens_awarded": 25, "new_balance": 75}
			call(t, impl, "/billing/verify", verification(orderID, paymentID), true, "", 200, want)
			providerMu.Lock()
			before := providerRequests
			delete(providerPayments, paymentID)
			providerMu.Unlock()
			call(t, impl, "/billing/verify", verification(orderID, paymentID), true, "", 200, want)
			providerMu.Lock()
			after := providerRequests
			providerMu.Unlock()
			if after != before {
				t.Fatalf("%s paid replay called provider", impl.name)
			}
			raw := webhook(captured(orderID, paymentID, 5000))
			call(t, impl, "/billing/webhook", raw, false, sign(razorpay.WebhookSecret, raw), 200, map[string]any{"status": "ok"})
			assertBalance(t, impl, 75000)
			var credits int
			if err := database.QueryRow(`SELECT count(*) FROM point_ledger WHERE payment_id=$1 AND entry_type='purchase_credit'`, orderID).Scan(&credits); err != nil {
				t.Fatal(err)
			}
			if credits != 1 {
				t.Fatalf("%s credits=%d", impl.name, credits)
			}
		}
	})
	t.Run("raw webhook signatures and non-capture events", func(t *testing.T) {
		for _, impl := range implementations {
			for _, raw := range [][]byte{[]byte(`{"event":"ignored"}`), []byte("null"), []byte(`{"event":"ignored","extra":true}`)} {
				call(t, impl, "/billing/webhook", raw, false, strings.ToUpper(sign(razorpay.WebhookSecret, raw)), 200, map[string]any{"status": "ok"})
			}
			call(t, impl, "/billing/webhook", []byte("{}\n"), false, sign(razorpay.WebhookSecret, []byte("{}")), 400, errorBody("Invalid webhook signature"))
			call(t, impl, "/billing/webhook", []byte("broken"), false, sign(razorpay.WebhookSecret, []byte("broken")), 400, errorBody("Invalid captured payment"))
			call(t, impl, "/billing/webhook", []byte(`{"event":"payment.captured"}`), false, sign(razorpay.WebhookSecret, []byte(`{"event":"payment.captured"}`)), 400, errorBody("Invalid captured payment"))
			call(t, impl, "/billing/webhook", []byte(strings.Repeat(" ", 256*1024+1)), false, "bad", 413, errorBody("Request body is too large"))
			missing := webhook(captured("order_missing", "pay_missing123", 5000))
			call(t, impl, "/billing/webhook", missing, false, sign(razorpay.WebhookSecret, missing), 503, errorBody("Order not found"))
		}
	})
	t.Run("webhook mismatch and conflicting linked payment", func(t *testing.T) {
		for i, impl := range implementations {
			orderID := seed(t, impl, "webhookconflict", true, fmt.Sprintf("pay_webhookfirst%d", i), 5000, 25000)
			for _, tc := range []struct {
				amount  int
				status  int
				message string
			}{{5001, 400, "Payment details do not match order"}, {5000, 409, "Payment is already linked differently"}} {
				raw := webhook(captured(orderID, fmt.Sprintf("pay_webhooksecond%d", i), tc.amount))
				call(t, impl, "/billing/webhook", raw, false, sign(razorpay.WebhookSecret, raw), tc.status, errorBody(tc.message))
			}
			assertBalance(t, impl, 75000)
		}
	})
	t.Run("webhook amount outside SQL integer range", func(t *testing.T) {
		for i, impl := range implementations {
			orderID := seed(t, impl, "largeamount", false, "", 5000, 25000)
			raw := webhook(captured(orderID, fmt.Sprintf("pay_largeamount%d", i), 2147483648))
			call(t, impl, "/billing/webhook", raw, false, sign(razorpay.WebhookSecret, raw), 500, errorBody("Payment verification failed"))
		}
	})
	t.Run("concurrent verify and webhook replays grant one fractional credit", func(t *testing.T) {
		for i, impl := range implementations {
			orderID := seed(t, impl, "concurrent", false, "", 5000, 12345)
			paymentID := fmt.Sprintf("pay_concurrent%d", i)
			payment := captured(orderID, paymentID, 5000)
			providerMu.Lock()
			providerPayments[paymentID] = payment
			providerMu.Unlock()
			raw := webhook(payment)
			var wait sync.WaitGroup
			for n := range 8 {
				wait.Add(1)
				go func() {
					defer wait.Done()
					if n%2 == 0 {
						call(t, impl, "/billing/webhook", raw, false, sign(razorpay.WebhookSecret, raw), 200, map[string]any{"status": "ok"})
					} else {
						call(t, impl, "/billing/verify", verification(orderID, paymentID), true, "", 200, map[string]any{"success": true, "tokens_awarded": 12.345, "new_balance": 87.345})
					}
				}()
			}
			wait.Wait()
			assertBalance(t, impl, 87345)
			var credits int
			if err := database.QueryRow(`SELECT count(*) FROM point_ledger WHERE payment_id=$1`, orderID).Scan(&credits); err != nil {
				t.Fatal(err)
			}
			if credits != 1 {
				t.Fatalf("%s concurrent credits=%d", impl.name, credits)
			}
		}
	})
	t.Run("failed credit rolls back payment claim", func(t *testing.T) {
		for i, impl := range implementations {
			orderID := seed(t, impl, "overflow", false, "", 5000, 25000)
			if _, err := database.Exec(`UPDATE users SET balance_millis=9223372036854775807 WHERE id=$1`, impl.userID); err != nil {
				t.Fatal(err)
			}
			raw := webhook(captured(orderID, fmt.Sprintf("pay_overflow%d", i), 5000))
			call(t, impl, "/billing/webhook", raw, false, sign(razorpay.WebhookSecret, raw), 500, errorBody("Payment verification failed"))
			var status string
			var linked sql.NullString
			if err := database.QueryRow(`SELECT status,razorpay_payment_id FROM payments WHERE razorpay_order_id=$1`, orderID).Scan(&status, &linked); err != nil {
				t.Fatal(err)
			}
			if status != "created" || linked.Valid {
				t.Fatalf("%s failed credit was not rolled back: %q %v", impl.name, status, linked)
			}
		}
	})
}
