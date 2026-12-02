package observability

import (
	"context"
	"net/http"
	"net/http/httptest"
	"testing"

	"go.opentelemetry.io/otel"
	"go.opentelemetry.io/otel/propagation"
	sdktrace "go.opentelemetry.io/otel/sdk/trace"
	"go.opentelemetry.io/otel/sdk/trace/tracetest"
)

func TestDiagnosticsOptOutDropsRequestAndJobSpans(t *testing.T) {
	spanRecorder := tracetest.NewSpanRecorder()
	tracerProvider := sdktrace.NewTracerProvider(
		sdktrace.WithSampler(optOutSampler{next: sdktrace.ParentBased(sdktrace.AlwaysSample())}),
		sdktrace.WithSpanProcessor(spanRecorder),
	)
	previousProvider := otel.GetTracerProvider()
	otel.SetTracerProvider(tracerProvider)
	defer otel.SetTracerProvider(previousProvider)

	serve := func(optedOut bool) propagation.MapCarrier {
		carrier := propagation.MapCarrier{}
		handler := Middleware(http.HandlerFunc(func(writer http.ResponseWriter, request *http.Request) {
			otel.GetTextMapPropagator().Inject(request.Context(), carrier)
		}))
		request := httptest.NewRequest(http.MethodGet, "/presentations", nil)
		if optedOut {
			request.AddCookie(&http.Cookie{Name: DiagnosticsCookieName, Value: DiagnosticsOffValue})
		}
		handler.ServeHTTP(httptest.NewRecorder(), request)
		return carrier
	}
	startJob := func(carrier propagation.MapCarrier) {
		ctx := otel.GetTextMapPropagator().Extract(context.Background(), carrier)
		_, span := otel.Tracer("test").Start(ctx, "generation.job")
		span.End()
	}

	startJob(serve(true))
	if spans := spanRecorder.Ended(); len(spans) != 0 {
		t.Fatalf("opted-out request recorded %d spans", len(spans))
	}

	startJob(serve(false))
	if spans := spanRecorder.Ended(); len(spans) != 2 {
		t.Fatalf("request with diagnostics on recorded %d spans, want 2", len(spans))
	}
}
