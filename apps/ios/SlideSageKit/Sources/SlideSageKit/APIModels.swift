import Foundation

// Auth and profile bodies are camelCase; presentation bodies are snake_case.
// Every type names its keys explicitly rather than relying on a global key
// strategy, so the two conventions never interfere.

public struct User: Codable, Equatable, Identifiable, Sendable {
	public var id: String
	public var name: String
	public var email: String
	public var emailVerified: Bool
	public var image: String?
	/// The points balance, in display points.
	public var slideTokens: Double

	public init(id: String, name: String, email: String, emailVerified: Bool, image: String?, slideTokens: Double) {
		self.id = id
		self.name = name
		self.email = email
		self.emailVerified = emailVerified
		self.image = image
		self.slideTokens = slideTokens
	}
}

/// The body every sign-in endpoint returns. `token` is the JWT to send as
/// `Authorization: Bearer`.
public struct SignInResponse: Decodable, Sendable {
	public var token: String
	public var user: User
}

/// `/auth/get-session` answers `null` with status 200 for a missing or invalid
/// token, so the client maps that to `nil` rather than an error.
public struct SessionResponse: Decodable, Sendable {
	public var session: Session
	public var user: User

	public struct Session: Decodable, Sendable {
		public var id: String
		public var token: String
		public var expiresAt: Date
	}
}

public enum PresentationStatus: Hashable, Sendable, Codable {
	case generating, ready, failed
	case unknown(String)

	public init(from decoder: Decoder) throws {
		let value = try decoder.singleValueContainer().decode(String.self)
		switch value {
		case "generating": self = .generating
		case "ready": self = .ready
		case "failed": self = .failed
		default: self = .unknown(value)
		}
	}

	public func encode(to encoder: Encoder) throws {
		var container = encoder.singleValueContainer()
		switch self {
		case .generating: try container.encode("generating")
		case .ready: try container.encode("ready")
		case .failed: try container.encode("failed")
		case .unknown(let value): try container.encode(value)
		}
	}
}

public struct PresentationSummary: Codable, Hashable, Identifiable, Sendable {
	public var id: String
	public var title: String
	public var prompt: String
	public var slideCount: Int
	public var status: PresentationStatus
	public var hasResearch: Bool
	public var createdAt: Date
	public var updatedAt: Date

	private enum CodingKeys: String, CodingKey {
		case id, title, prompt, status
		case slideCount = "slide_count"
		case hasResearch = "has_research"
		case createdAt = "created_at"
		case updatedAt = "updated_at"
	}
}

public struct PresentationPage: Decodable, Sendable {
	public var presentations: [PresentationSummary]
	public var total: Int
	public var limit: Int
	public var offset: Int
	public var hasMore: Bool

	private enum CodingKeys: String, CodingKey {
		case presentations, total, limit, offset
		case hasMore = "has_more"
	}
}

/// `GET /presentations/{id}/document`: the current revision, its document, and
/// the assets it references keyed by SHA-256.
public struct DocumentResponse: Decodable, Sendable {
	public var revision: Revision
	public var document: CardDocument
	public var assets: [String: Asset]

	public struct Revision: Decodable, Sendable {
		public var revision: Int
		public var cardCount: Int
		public var schemaVersion: Int
	}
}

public struct Asset: Decodable, Equatable, Sendable {
	public var mimeType: String
	public var width: Int
	public var height: Int
	/// Set for a hotlinked stock photo, which loads directly without auth.
	public var url: URL?
}
