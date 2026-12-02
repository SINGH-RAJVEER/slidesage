import Foundation
import Observation
import SlideSageKit

/// Session state for the whole app. The JWT lives in the token store; the API
/// client reads it on every request.
@MainActor
@Observable
final class AppModel {
	enum State: Equatable {
		case restoring
		case signedOut
		case signedIn(User)
	}

	private(set) var state: State = .restoring
	let api: APIClient
	private let tokens: TokenStore

	init(baseURL: URL, tokens: TokenStore) {
		self.tokens = tokens
		api = APIClient(baseURL: baseURL, token: { tokens.load() })
	}

	/// Checks a stored token on launch. Network failures keep the token so a
	/// later launch can try again; only the server rejecting it signs out.
	func restoreSession() async {
		guard tokens.load() != nil else {
			state = .signedOut
			return
		}
		do {
			if let session = try await api.currentSession() {
				state = .signedIn(session.user)
			} else {
				tokens.clear()
				state = .signedOut
			}
		} catch {
			state = .signedOut
		}
	}

	func signIn(email: String, password: String) async throws {
		finish(try await api.signIn(email: email, password: password))
	}

	func sendSignInCode(email: String) async throws {
		try await api.sendSignInCode(email: email)
	}

	func signIn(email: String, code: String) async throws {
		finish(try await api.signIn(email: email, code: code))
	}

	func signOut() {
		tokens.clear()
		state = .signedOut
	}

	/// Signs out when a request reports the token is no longer accepted.
	func handle(_ error: Error) {
		if let error = error as? APIError, error.isUnauthorized {
			signOut()
		}
	}

	private func finish(_ response: SignInResponse) {
		tokens.save(response.token)
		state = .signedIn(response.user)
	}
}
