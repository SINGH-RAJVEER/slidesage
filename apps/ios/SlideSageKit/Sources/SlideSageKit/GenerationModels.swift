import Foundation

struct GenerationRequest: Encodable {
	let topic: String
	let slideCount: Int
	let jobID: UUID

	private enum CodingKeys: String, CodingKey {
		case topic
		case slideCount = "slide_count"
		case jobID = "job_id"
	}
}

public struct GenerationReceipt: Decodable, Sendable {
	public let jobID: String
	public let presentationID: String

	private enum CodingKeys: String, CodingKey {
		case jobID = "job_id"
		case presentationID = "presentation_id"
	}
}

public struct GenerationStatus: Decodable, Sendable {
	public let status: String
	public let progress: Progress
	public let error: String?

	public struct Progress: Decodable, Sendable {
		public let completed: Int
		public let total: Int
	}
}
