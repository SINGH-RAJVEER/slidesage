import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// Sends one HTTP request. `URLSession` conforms; tests substitute a stub.
public protocol HTTPTransport: Sendable {
	func send(_ request: URLRequest) async throws -> (Data, HTTPURLResponse)
}

extension URLSession: HTTPTransport {
	public func send(_ request: URLRequest) async throws -> (Data, HTTPURLResponse) {
		let (data, response) = try await data(for: request)
		guard let http = response as? HTTPURLResponse else {
			throw URLError(.badServerResponse)
		}
		return (data, http)
	}
}

/// The SlideSage API as the app uses it. Requests carry the stored JWT as a
/// bearer token; cookies are never used.
public struct APIClient: Sendable {
	public var baseURL: URL
	private let transport: HTTPTransport
	private let token: @Sendable () -> String?

	/// - Parameters:
	///   - baseURL: The API origin without a path, such as `https://api.slidesage.app`.
	///   - token: Returns the current JWT, or `nil` when signed out.
	public init(baseURL: URL, transport: HTTPTransport = URLSession.shared, token: @escaping @Sendable () -> String?) {
		self.baseURL = baseURL
		self.transport = transport
		self.token = token
	}

	// MARK: Auth

	public func signIn(email: String, password: String) async throws -> SignInResponse {
		try await post("/auth/sign-in/email", body: ["email": JSONValue.string(email), "password": .string(password), "rememberMe": .bool(true)])
	}

	/// Emails a one-time sign-in code.
	public func sendSignInCode(email: String) async throws {
		let _: Ignored = try await post("/auth/email-otp/send-verification-otp", body: ["email": JSONValue.string(email), "type": .string("sign-in")])
	}

	public func signIn(email: String, code: String) async throws -> SignInResponse {
		try await post("/auth/sign-in/email-otp", body: ["email": JSONValue.string(email), "otp": .string(code), "rememberMe": .bool(true)])
	}

	/// The signed-in user, or `nil` when the stored token is missing or no longer valid.
	public func currentSession() async throws -> SessionResponse? {
		let data = try await send(request("GET", "/auth/get-session"))
		return try Self.decoder.decode(SessionResponse?.self, from: data)
	}

	// MARK: Presentations

	public func presentations(limit: Int = 20, offset: Int = 0) async throws -> PresentationPage {
		try await get("/presentations", query: [
			URLQueryItem(name: "limit", value: String(limit)),
			URLQueryItem(name: "offset", value: String(offset)),
		])
	}

	public func document(presentationID: String) async throws -> DocumentResponse {
		try await get("/presentations/\(Self.escape(presentationID))/document")
	}

	/// The bytes of a stored image. Hotlinked photos carry their own `url` on
	/// `Asset` and should be loaded from there instead.
	public func assetData(presentationID: String, assetID: String) async throws -> Data {
		try await send(request("GET", "/presentations/\(Self.escape(presentationID))/assets/\(Self.escape(assetID))"))
	}

	// MARK: Generation

	public func generatePresentation(topic: String, slideCount: Int, jobID: UUID) async throws -> GenerationReceipt {
		try await post("/presentation-jobs", body: GenerationRequest(topic: topic, slideCount: slideCount, jobID: jobID))
	}

	public func generationStatus(jobID: String) async throws -> GenerationStatus {
		try await get("/generation-jobs/\(Self.escape(jobID))")
	}

	// MARK: Plumbing

	private struct Ignored: Decodable {}

	private func get<Response: Decodable>(_ path: String, query: [URLQueryItem] = []) async throws -> Response {
		let data = try await send(request("GET", path, query: query))
		return try Self.decoder.decode(Response.self, from: data)
	}

	private func post<Response: Decodable>(_ path: String, body: some Encodable) async throws -> Response {
		var request = request("POST", path)
		request.setValue("application/json", forHTTPHeaderField: "Content-Type")
		request.httpBody = try JSONEncoder().encode(body)
		let data = try await send(request)
		return try Self.decoder.decode(Response.self, from: data)
	}

	private func request(_ method: String, _ path: String, query: [URLQueryItem] = []) -> URLRequest {
		var components = URLComponents(url: baseURL, resolvingAgainstBaseURL: false) ?? URLComponents()
		components.percentEncodedPath = components.percentEncodedPath.trimmingSuffix("/") + path
		components.queryItems = query.isEmpty ? nil : query
		var request = URLRequest(url: components.url ?? baseURL)
		request.httpMethod = method
		request.setValue("application/json", forHTTPHeaderField: "Accept")
		if let token = token() {
			request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
		}
		return request
	}

	private func send(_ request: URLRequest) async throws -> Data {
		let (data, response) = try await transport.send(request)
		guard (200..<300).contains(response.statusCode) else {
			throw APIError.from(
				status: response.statusCode,
				data: data,
				retryAfter: response.value(forHTTPHeaderField: "Retry-After")
			)
		}
		return data
	}

	private static func escape(_ segment: String) -> String {
		segment.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed.subtracting(CharacterSet(charactersIn: "/"))) ?? segment
	}

	static let decoder: JSONDecoder = {
		let decoder = JSONDecoder()
		decoder.dateDecodingStrategy = .custom { decoder in
			let container = try decoder.singleValueContainer()
			let text = try container.decode(String.self)
			guard let date = RFC3339.parse(text) else {
				throw DecodingError.dataCorruptedError(in: container, debugDescription: "Invalid date \(text)")
			}
			return date
		}
		return decoder
	}()
}

/// A JSON request body value.
enum JSONValue: Encodable {
	case string(String)
	case bool(Bool)

	func encode(to encoder: Encoder) throws {
		var container = encoder.singleValueContainer()
		switch self {
		case .string(let value): try container.encode(value)
		case .bool(let value): try container.encode(value)
		}
	}
}

/// Parses the RFC 3339 timestamps Go writes, which carry up to nine fractional
/// digits. Fractions are cut to milliseconds before parsing.
enum RFC3339 {
	static func parse(_ text: String) -> Date? {
		var value = text
		if let dot = value.firstIndex(of: ".") {
			let fractionStart = value.index(after: dot)
			let fractionEnd = value[fractionStart...].firstIndex { !$0.isNumber } ?? value.endIndex
			var fraction = String(value[fractionStart..<fractionEnd].prefix(3))
			while fraction.count < 3 { fraction += "0" }
			value = String(value[..<fractionStart]) + fraction + String(value[fractionEnd...])
			return withFraction.date(from: value)
		}
		return withoutFraction.date(from: value)
	}

	nonisolated(unsafe) private static let withFraction: ISO8601DateFormatter = {
		let formatter = ISO8601DateFormatter()
		formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
		return formatter
	}()

	nonisolated(unsafe) private static let withoutFraction: ISO8601DateFormatter = {
		let formatter = ISO8601DateFormatter()
		formatter.formatOptions = [.withInternetDateTime]
		return formatter
	}()
}

private extension String {
	func trimmingSuffix(_ suffix: String) -> String {
		hasSuffix(suffix) ? String(dropLast(suffix.count)) : self
	}
}
