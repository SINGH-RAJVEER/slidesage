package observability

import (
	"context"
	"net/http"

	sdktrace "go.opentelemetry.io/otel/sdk/trace"
	"go.opentelemetry.io/otel/trace"
)

// DiagnosticsCookieName marks a browser whose user turned diagnostics off in
// settings. The auth package keeps it in step with the stored choice.
const (
	DiagnosticsCookieName = "slidesage_diagnostics"
	DiagnosticsOffValue   = "off"
)

type diagnosticsOptOutKey struct{}

// DiagnosticsOptedOut reports whether the request carries the opt-out cookie.
func DiagnosticsOptedOut(request *http.Request) bool {
	cookie, err := request.Cookie(DiagnosticsCookieName)
	return err == nil && cookie.Value == DiagnosticsOffValue
}

// WithoutDiagnostics marks a context so spans started from it are not sampled.
func WithoutDiagnostics(ctx context.Context) context.Context {
	return context.WithValue(ctx, diagnosticsOptOutKey{}, true)
}

// DiagnosticsOptOut drops the traces of requests from users who turned
// diagnostics off. It must wrap Tracing so the flag is set before the server
// span starts. Children of the unsampled span, including generation jobs that
// inherit its trace context, are dropped by the parent-based sampler.
func DiagnosticsOptOut(next http.Handler) http.Handler {
	return http.HandlerFunc(func(writer http.ResponseWriter, request *http.Request) {
		if DiagnosticsOptedOut(request) {
			request = request.WithContext(WithoutDiagnostics(request.Context()))
		}
		next.ServeHTTP(writer, request)
	})
}

// optOutSampler drops spans started from an opted-out context and defers every
// other decision to the configured sampler.
type optOutSampler struct {
	next sdktrace.Sampler
}

func (sampler optOutSampler) ShouldSample(parameters sdktrace.SamplingParameters) sdktrace.SamplingResult {
	if optedOut, _ := parameters.ParentContext.Value(diagnosticsOptOutKey{}).(bool); optedOut {
		return sdktrace.SamplingResult{
			Decision:   sdktrace.Drop,
			Tracestate: trace.SpanContextFromContext(parameters.ParentContext).TraceState(),
		}
	}
	return sampler.next.ShouldSample(parameters)
}

func (sampler optOutSampler) Description() string {
	return "DiagnosticsOptOut{" + sampler.next.Description() + "}"
}
