package auth

import (
	"net/http"

	"github.com/SINGH-RAJVEER/SlideSage/apps/api/internal/observability"
)

// syncDiagnosticsCookie mirrors the user's diagnostics choice into the cookie
// the tracing middleware reads, since that middleware runs before the request
// is authenticated. The cookie is only written when it disagrees with the
// stored choice.
func (service *Service) syncDiagnosticsCookie(writer http.ResponseWriter, request *http.Request, enabled bool) {
	optedOut := observability.DiagnosticsOptedOut(request)
	if optedOut == !enabled {
		return
	}
	cookie := &http.Cookie{Name: observability.DiagnosticsCookieName, Path: "/", HttpOnly: true, Secure: service.config.SecureCookies, SameSite: service.config.SameSite}
	if enabled {
		cookie.MaxAge = -1
	} else {
		cookie.Value = observability.DiagnosticsOffValue
		cookie.Expires = service.config.Now().AddDate(1, 0, 0)
	}
	http.SetCookie(writer, cookie)
}
