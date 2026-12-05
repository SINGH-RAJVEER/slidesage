import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import XCTest
@testable import SlideSageKit

/// Answers each request with a canned response and records what was sent.
private final class StubTransport: HTTPTransport, @unchecked Sendable {
	private let lock = NSLock()
	private var responses: [(Int, String, [String: String])]
	private(set) var requests: [URLRequest] = []

	init(_ responses: [(Int, String, [String: String])]) {
		self.responses = responses
	}

	func send(_ request: URLRequest) async throws -> (Data, HTTPURLResponse) {
		let (status, body, headers) = lock.withLock {
			requests.append(request)
			return responses.removeFirst()
		}
		let response = HTTPURLResponse(url: request.url!, statusCode: status, httpVersion: nil, headerFields: headers)!
		return (Data(body.utf8), response)
	}
}

final class APIClientTests: XCTestCase {
	private let user = #"{"id":"u1","name":"Ada","email":"ada@example.com","emailVerified":true,"image":null,"slideTokens":12.5,"landingPage":"generate"}"#

	private func client(_ transport: StubTransport, token: String? = "jwt") -> APIClient {
		APIClient(baseURL: URL(string: "https://api.example.test")!, transport: transport, token: { token })
	}

	func testPasswordSignInPostsCredentialsAndReturnsToken() async throws {
		let transport = StubTransport([(200, #"{"redirect":false,"token":"t1","url":null,"user":\#(user)}"#, [:])])
		let response = try await client(transport, token: nil).signIn(email: "ada@example.com", password: "secret")
		XCTAssertEqual(response.token, "t1")
		XCTAssertEqual(response.user.slideTokens, 12.5)

		let request = try XCTUnwrap(transport.requests.first)
		XCTAssertEqual(request.url?.absoluteString, "https://api.example.test/auth/sign-in/email")
		XCTAssertEqual(request.httpMethod, "POST")
		XCTAssertNil(request.value(forHTTPHeaderField: "Authorization"))
		let body = try JSONSerialization.jsonObject(with: XCTUnwrap(request.httpBody)) as? [String: Any]
		XCTAssertEqual(body?["email"] as? String, "ada@example.com")
		XCTAssertEqual(body?["rememberMe"] as? Bool, true)
	}

	func testSessionIsNilWhenServerAnswersNull() async throws {
		let transport = StubTransport([(200, "null", [:])])
		let session = try await client(transport).currentSession()
		XCTAssertNil(session)
		XCTAssertEqual(transport.requests.first?.value(forHTTPHeaderField: "Authorization"), "Bearer jwt")
	}

	func testSessionDecodesGoTimestamps() async throws {
		let body = #"{"session":{"id":"s1","token":"jwt","userId":"u1","expiresAt":"2026-12-03T10:15:30.123456789Z"},"user":\#(user)}"#
		let session = try await client(StubTransport([(200, body, [:])])).currentSession()
		let expected = Date(timeIntervalSince1970: 1_796_292_930.123)
		XCTAssertEqual(try XCTUnwrap(session?.session.expiresAt).timeIntervalSince1970, expected.timeIntervalSince1970, accuracy: 0.001)
	}

	func testPresentationPageUsesSnakeCase() async throws {
		let body = #"""
		{"presentations":[{"id":"p1","title":"Deck","prompt":"Topic","slide_count":8,"status":"ready","has_research":true,"created_at":"2026-12-01T09:00:00Z","updated_at":"2026-12-02T09:00:00.5+05:30"}],"total":21,"limit":20,"offset":0,"has_more":true}
		"""#
		let transport = StubTransport([(200, body, [:])])
		let page = try await client(transport).presentations(limit: 20, offset: 0)
		XCTAssertTrue(page.hasMore)
		XCTAssertEqual(page.presentations[0].slideCount, 8)
		XCTAssertEqual(page.presentations[0].status, .ready)
		XCTAssertEqual(transport.requests.first?.url?.absoluteString, "https://api.example.test/presentations?limit=20&offset=0")
	}

	func testGeneralErrorShape() async {
		let transport = StubTransport([(404, #"{"error":{"message":"Presentation not found"}}"#, [:])])
		do {
			_ = try await client(transport).document(presentationID: "p1")
			XCTFail("expected an error")
		} catch let error as APIError {
			XCTAssertEqual(error, APIError(status: 404, message: "Presentation not found"))
		} catch {
			XCTFail("unexpected \(error)")
		}
	}

	func testAuthErrorShapeAndRetryAfter() async {
		let transport = StubTransport([(429, #"{"code":"RATE_LIMITED","message":"Slow down"}"#, ["Retry-After": "30"])])
		do {
			_ = try await client(transport).signIn(email: "a@b.c", code: "123456")
			XCTFail("expected an error")
		} catch let error as APIError {
			XCTAssertEqual(error, APIError(status: 429, message: "Slow down", code: "RATE_LIMITED", retryAfter: 30))
		} catch {
			XCTFail("unexpected \(error)")
		}
	}

	func testNonJSONErrorBecomesServiceFailure() async {
		let transport = StubTransport([(502, "<html>Bad gateway</html>", [:])])
		do {
			_ = try await client(transport).presentations()
			XCTFail("expected an error")
		} catch let error as APIError {
			XCTAssertEqual(error.status, 502)
			XCTAssertEqual(error.message, "SlideSage is unavailable right now. Try again shortly.")
		} catch {
			XCTFail("unexpected \(error)")
		}
	}

	func testDocumentResponseCarriesAssets() async throws {
		let body = #"""
		{"revision":{"revision":3,"sha256":"x","byteSize":10,"cardCount":1,"schemaVersion":3},"document":{"schemaVersion":3,"title":"T","theme":"grove","cardOrder":["c1"],"cards":{"c1":{"id":"c1","takeaway":"Point","role":"opening","layout":"cover","nodes":[{"id":"n1","type":"image","assetId":"abc","alt":"Hills","fit":"cover","focus":{"x":0.5,"y":0.3}}],"sourceIds":[]}}},"assets":{"abc":{"mimeType":"image/jpeg","byteSize":1,"width":1600,"height":900,"source":{"provider":"unsplash"},"url":"https://images.example.test/abc.jpg"}}}
		"""#
		let transport = StubTransport([(200, body, [:])])
		let response = try await client(transport).document(presentationID: "p/1")
		XCTAssertEqual(response.revision.revision, 3)
		XCTAssertEqual(response.assets["abc"]?.url?.absoluteString, "https://images.example.test/abc.jpg")
		guard case .image(let image) = response.document.orderedCards[0].nodes[0] else { return XCTFail("expected image") }
		XCTAssertEqual(image.focus, FocusPoint(x: 0.5, y: 0.3))
		XCTAssertEqual(transport.requests.first?.url?.absoluteString, "https://api.example.test/presentations/p%2F1/document")
	}
}

extension APIClientTests {
	func testGenerationSubmitsStableJobIDAndReadsProgress() async throws {
		let jobID = try XCTUnwrap(UUID(uuidString: "01234567-89ab-cdef-0123-456789abcdef"))
		let transport = StubTransport([
			(202, #"{"job_id":"job-1","presentation_id":"deck-1","status":"queued"}"#, [:]),
			(200, #"{"id":"job-1","status":"running","progress":{"completed":2,"total":8}}"#, [:]),
		])
		let api = client(transport)
		let receipt = try await api.generatePresentation(topic: "City heat", slideCount: 8, jobID: jobID)
		let status = try await api.generationStatus(jobID: receipt.jobID)

		XCTAssertEqual(receipt.presentationID, "deck-1")
		XCTAssertEqual(status.status, "running")
		XCTAssertEqual(status.progress.completed, 2)
		XCTAssertEqual(status.progress.total, 8)
		let submit = transport.requests[0]
		XCTAssertEqual(submit.httpMethod, "POST")
		XCTAssertEqual(submit.url?.path, "/presentation-jobs")
		XCTAssertEqual(submit.value(forHTTPHeaderField: "Authorization"), "Bearer jwt")
		let body = try JSONSerialization.jsonObject(with: XCTUnwrap(submit.httpBody)) as? [String: Any]
		XCTAssertEqual(body?["topic"] as? String, "City heat")
		XCTAssertEqual(body?["slide_count"] as? Int, 8)
		XCTAssertEqual(body?["job_id"] as? String, jobID.uuidString)
		XCTAssertEqual(transport.requests[1].url?.path, "/generation-jobs/job-1")
	}
}
