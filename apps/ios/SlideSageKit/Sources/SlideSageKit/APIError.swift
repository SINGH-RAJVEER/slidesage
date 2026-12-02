import Foundation

/// A failed API call. The API reports errors in two shapes:
/// `{ "error": { "message" } }` in general, and top-level `code` and `message`
/// from auth routes. Both decode into `message` and an optional `code`.
public struct APIError: Error, Equatable, Sendable, LocalizedError {
	public var status: Int
	public var message: String
	/// A machine-readable code such as `EMAIL_NOT_VERIFIED` or `RATE_LIMITED`.
	public var code: String?
	/// Seconds to wait before retrying, from `Retry-After` on a `429`.
	public var retryAfter: TimeInterval?

	public init(status: Int, message: String, code: String? = nil, retryAfter: TimeInterval? = nil) {
		self.status = status
		self.message = message
		self.code = code
		self.retryAfter = retryAfter
	}

	public var errorDescription: String? { message }

	public var isUnauthorized: Bool { status == 401 }

	private struct Envelope: Decodable {
		struct Inner: Decodable {
			var message: String?
			var code: String?
		}

		var error: Inner?
		var message: String?
		var code: String?
	}

	/// Builds an error from a non-success response. A body that is not JSON,
	/// such as a proxy's HTML page, becomes a generic service failure.
	static func from(status: Int, data: Data, retryAfter: String?) -> APIError {
		let envelope = try? JSONDecoder().decode(Envelope.self, from: data)
		let message = envelope?.error?.message ?? envelope?.message ?? defaultMessage(for: status)
		let code = envelope?.code ?? envelope?.error?.code
		return APIError(
			status: status,
			message: message,
			code: code,
			retryAfter: retryAfter.flatMap(TimeInterval.init)
		)
	}

	private static func defaultMessage(for status: Int) -> String {
		switch status {
		case 401: "Please sign in again."
		case 404: "Not found."
		case 429: "Too many requests. Try again shortly."
		case 500...: "SlideSage is unavailable right now. Try again shortly."
		default: "Request failed (\(status))."
		}
	}
}
