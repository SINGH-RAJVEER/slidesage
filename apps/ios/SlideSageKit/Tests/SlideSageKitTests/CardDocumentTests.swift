import Foundation
import XCTest
@testable import SlideSageKit

final class CardDocumentTests: XCTestCase {
	private func fixture(_ name: String) throws -> Data {
		let url = try XCTUnwrap(Bundle.module.url(forResource: name, withExtension: "json", subdirectory: "Fixtures"))
		return try Data(contentsOf: url)
	}

	func testDecodesEveryCuratedTemplate() throws {
		let documents = try JSONDecoder().decode([String: CardDocument].self, from: fixture("templates"))
		XCTAssertEqual(documents.count, 6)
		for (name, document) in documents {
			XCTAssertEqual(document.orderedCards.count, document.cardOrder.count, name)
			for card in document.orderedCards {
				XCTAssertFalse(card.nodes.isEmpty, "\(name) \(card.id)")
				if case .unknown(let layout) = card.layout {
					XCTFail("\(name) \(card.id) has unknown layout \(layout)")
				}
				for node in card.nodes {
					if case .unknown(_, let type) = node {
						XCTFail("\(name) \(card.id) has unknown node \(type)")
					}
				}
			}
		}
	}

	func testDecodesWidgetsAndToleratesUnknownTypes() throws {
		let document = try JSONDecoder().decode(CardDocument.self, from: fixture("widgets"))
		let cards = document.orderedCards
		XCTAssertEqual(cards.map(\.layout), [.chart, .dashboard, .unknown("timeline")])

		guard case .heading(_, let heading) = cards[0].nodes[0] else { return XCTFail("expected heading") }
		XCTAssertEqual(heading, [TextRun(text: "Revenue "), TextRun(text: "doubled", bold: true)])
		guard case .chart(let chart) = cards[0].nodes[1] else { return XCTFail("expected chart") }
		XCTAssertEqual(chart.kind, .stackedColumn)
		XCTAssertEqual(chart.series[0].values, [1.5, 2])
		XCTAssertEqual(chart.prefix, "$")
		XCTAssertEqual(cards[0].notes, "Mention the retail dip.")

		XCTAssertTrue(cards[1].nodes.allSatisfy(\.isWidget))
		guard case .callout(let callout) = cards[1].nodes[2] else { return XCTFail("expected callout") }
		XCTAssertEqual(callout.tone, .caution)
		XCTAssertTrue(callout.text[0].italic)

		XCTAssertEqual(cards[2].nodes[0], .unknown(id: "n_x", type: "timeline"))
		XCTAssertEqual(cards[2].nodes[1], .quote(id: "n_q", text: [TextRun(text: "Onward")], attribution: nil))
	}

	func testRejectsUnreadableSchemaVersion() {
		let json = #"{"schemaVersion":4,"title":"t","theme":"slate","cardOrder":[],"cards":{}}"#
		XCTAssertThrowsError(try JSONDecoder().decode(CardDocument.self, from: Data(json.utf8)))
	}

	func testReadsOlderSchemaVersions() throws {
		let json = #"{"schemaVersion":1,"title":"t","theme":"paper","cardOrder":[],"cards":{}}"#
		let document = try JSONDecoder().decode(CardDocument.self, from: Data(json.utf8))
		XCTAssertEqual(document.schemaVersion, 1)
	}
}

final class CardThemeTests: XCTestCase {
	/// The bundled copy must match the file the API generates from `libs/cards`.
	func testBundledThemesMatchGeneratedThemes() throws {
		let generated = URL(fileURLWithPath: #filePath)
			.deletingLastPathComponent()
			.appendingPathComponent("../../../../api/internal/cards/data/themes.json")
			.standardizedFileURL
		let bundled = URL(fileURLWithPath: #filePath)
			.deletingLastPathComponent()
			.appendingPathComponent("../../Sources/SlideSageKit/Resources/themes.json")
			.standardizedFileURL
		XCTAssertEqual(try Data(contentsOf: bundled), try Data(contentsOf: generated), "Copy apps/api/internal/cards/data/themes.json into SlideSageKit/Sources/SlideSageKit/Resources")
	}

	func testLoadsEveryTheme() {
		XCTAssertEqual(
			Set(CardThemes.all.keys),
			["slate", "paper", "ember", "ocean", "grove", "orchid", "sand", "cobalt", "mono"]
		)
		XCTAssertTrue(CardThemes.theme(.slate).isDark)
		XCTAssertFalse(CardThemes.theme(ThemeID(rawValue: "paper")).isDark)
		XCTAssertTrue(CardThemes.theme(ThemeID(rawValue: "cobalt")).isDark)
		XCTAssertEqual(CardThemes.theme(ThemeID(rawValue: "missing")), CardThemes.theme(.slate))
	}
}
