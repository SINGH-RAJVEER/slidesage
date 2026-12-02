import Foundation

/// A presentation as the API stores it: schema version 3 of the card document
/// owned by `libs/cards`. Versions 1 and 2 only lacked node types and layouts,
/// so they decode with the same types.
///
/// The app only reads documents. Unknown layouts and node types decode to an
/// `unknown` case instead of failing, so a newer server degrades gracefully.
public struct CardDocument: Codable, Equatable, Sendable {
	public static let readableSchemaVersions: ClosedRange<Int> = 1...3

	public var schemaVersion: Int
	public var title: String
	public var theme: ThemeID
	public var cardOrder: [String]
	public var cards: [String: Card]

	/// Cards in presentation order. IDs missing from `cards` are skipped.
	public var orderedCards: [Card] {
		cardOrder.compactMap { cards[$0] }
	}

	public init(from decoder: Decoder) throws {
		let container = try decoder.container(keyedBy: CodingKeys.self)
		schemaVersion = try container.decode(Int.self, forKey: .schemaVersion)
		guard Self.readableSchemaVersions.contains(schemaVersion) else {
			throw DecodingError.dataCorruptedError(
				forKey: .schemaVersion,
				in: container,
				debugDescription: "Unsupported card schema version \(schemaVersion)"
			)
		}
		title = try container.decode(String.self, forKey: .title)
		theme = try container.decode(ThemeID.self, forKey: .theme)
		cardOrder = try container.decode([String].self, forKey: .cardOrder)
		cards = try container.decode([String: Card].self, forKey: .cards)
	}

	private enum CodingKeys: String, CodingKey {
		case schemaVersion, title, theme, cardOrder, cards
	}
}

/// A named colour scheme. Unknown names fall back to slate when rendered.
public struct ThemeID: RawRepresentable, Codable, Hashable, Sendable {
	public var rawValue: String
	public init(rawValue: String) { self.rawValue = rawValue }

	public init(from decoder: Decoder) throws {
		rawValue = try decoder.singleValueContainer().decode(String.self)
	}

	public func encode(to encoder: Encoder) throws {
		var container = encoder.singleValueContainer()
		try container.encode(rawValue)
	}

	public static let slate = ThemeID(rawValue: "slate")
}

public struct Card: Codable, Equatable, Identifiable, Sendable {
	public var id: String
	/// The one point this card makes.
	public var takeaway: String
	public var role: String
	public var layout: CardLayout
	public var nodes: [ContentNode]
	public var sourceIds: [String]
	public var notes: String?
}

public enum CardLayout: Equatable, Hashable, Sendable, Codable {
	case title, statement, bullets, comparison, process, quote, stats
	case imageLeft, imageRight, cover, chart, table, dashboard
	case unknown(String)

	public init(rawValue: String) {
		switch rawValue {
		case "title": self = .title
		case "statement": self = .statement
		case "bullets": self = .bullets
		case "comparison": self = .comparison
		case "process": self = .process
		case "quote": self = .quote
		case "stats": self = .stats
		case "image-left": self = .imageLeft
		case "image-right": self = .imageRight
		case "cover": self = .cover
		case "chart": self = .chart
		case "table": self = .table
		case "dashboard": self = .dashboard
		default: self = .unknown(rawValue)
		}
	}

	public var rawValue: String {
		switch self {
		case .title: "title"
		case .statement: "statement"
		case .bullets: "bullets"
		case .comparison: "comparison"
		case .process: "process"
		case .quote: "quote"
		case .stats: "stats"
		case .imageLeft: "image-left"
		case .imageRight: "image-right"
		case .cover: "cover"
		case .chart: "chart"
		case .table: "table"
		case .dashboard: "dashboard"
		case .unknown(let value): value
		}
	}

	public init(from decoder: Decoder) throws {
		self.init(rawValue: try decoder.singleValueContainer().decode(String.self))
	}

	public func encode(to encoder: Encoder) throws {
		var container = encoder.singleValueContainer()
		try container.encode(rawValue)
	}
}

/// A run of text with optional emphasis. Links are deliberately absent.
public struct TextRun: Codable, Equatable, Sendable {
	public var text: String
	public var bold: Bool
	public var italic: Bool

	public init(text: String, bold: Bool = false, italic: Bool = false) {
		self.text = text
		self.bold = bold
		self.italic = italic
	}

	public init(from decoder: Decoder) throws {
		let container = try decoder.container(keyedBy: CodingKeys.self)
		text = try container.decode(String.self, forKey: .text)
		bold = try container.decodeIfPresent(Bool.self, forKey: .bold) ?? false
		italic = try container.decodeIfPresent(Bool.self, forKey: .italic) ?? false
	}

	public func encode(to encoder: Encoder) throws {
		var container = encoder.container(keyedBy: CodingKeys.self)
		try container.encode(text, forKey: .text)
		if bold { try container.encode(true, forKey: .bold) }
		if italic { try container.encode(true, forKey: .italic) }
	}

	private enum CodingKeys: String, CodingKey {
		case text, bold, italic
	}
}

public typealias RichText = [TextRun]

extension Array where Element == TextRun {
	/// The text without emphasis, for accessibility labels and previews.
	public var plainText: String {
		map(\.text).joined()
	}
}

public struct ListItem: Codable, Equatable, Identifiable, Sendable {
	public var id: String
	public var text: RichText
}

public struct Step: Codable, Equatable, Identifiable, Sendable {
	public var id: String
	public var title: String
	public var detail: RichText?
}

public struct Column: Codable, Equatable, Identifiable, Sendable {
	public var id: String
	public var heading: String
	public var items: [ListItem]
}

public struct FocusPoint: Codable, Equatable, Sendable {
	public var x: Double
	public var y: Double
}

public enum WidgetSize: String, Codable, Sendable {
	case small, medium, large, full
}

public enum ChartKind: String, Codable, Sendable {
	case column, bar, stackedColumn = "stacked-column", line, area, pie, donut
}

public struct ChartSeries: Codable, Equatable, Identifiable, Sendable {
	public var id: String
	public var name: String
	/// One value per category, in category order.
	public var values: [Double]
}

public struct Meter: Codable, Equatable, Identifiable, Sendable {
	public var id: String
	public var label: String
	/// A percentage from 0 to 100.
	public var value: Double
}

public struct CardTableRow: Codable, Equatable, Identifiable, Sendable {
	public var id: String
	public var cells: [String]
}

public enum CalloutTone: String, Codable, Sendable {
	case note, positive, caution
}

public struct ImageNode: Codable, Equatable, Sendable {
	public var id: String
	/// SHA-256 of the stored bytes, or of `provider:providerId` for a hotlinked photo.
	public var assetId: String
	public var alt: String
	public var fit: Fit
	public var focus: FocusPoint?

	public enum Fit: String, Codable, Sendable {
		case cover, contain
	}
}

public struct ChartNode: Codable, Equatable, Sendable {
	public var id: String
	public var kind: ChartKind
	public var size: WidgetSize?
	public var categories: [String]
	public var series: [ChartSeries]
	public var prefix: String?
	public var suffix: String?
	public var caption: String?
}

public struct ProgressNode: Codable, Equatable, Sendable {
	public var id: String
	public var size: WidgetSize?
	public var items: [Meter]
}

public struct TableNode: Codable, Equatable, Sendable {
	public var id: String
	public var size: WidgetSize?
	public var columns: [String]
	public var rows: [CardTableRow]
}

public struct CalloutNode: Codable, Equatable, Sendable {
	public var id: String
	public var size: WidgetSize?
	public var tone: CalloutTone
	public var text: RichText
}

/// One content node of a card, discriminated by its `type` field.
public enum ContentNode: Equatable, Identifiable, Sendable {
	case heading(id: String, text: RichText)
	case paragraph(id: String, text: RichText)
	case bullets(id: String, items: [ListItem])
	case quote(id: String, text: RichText, attribution: String?)
	case stat(id: String, value: String, label: String)
	case steps(id: String, items: [Step])
	case columns(id: String, columns: [Column])
	case image(ImageNode)
	case chart(ChartNode)
	case progress(ProgressNode)
	case table(TableNode)
	case callout(CalloutNode)
	/// A node type this build does not know. It is skipped when rendering.
	case unknown(id: String, type: String)

	public var id: String {
		switch self {
		case .heading(let id, _), .paragraph(let id, _), .bullets(let id, _),
			.quote(let id, _, _), .stat(let id, _, _), .steps(let id, _),
			.columns(let id, _), .unknown(let id, _):
			id
		case .image(let node): node.id
		case .chart(let node): node.id
		case .progress(let node): node.id
		case .table(let node): node.id
		case .callout(let node): node.id
		}
	}

	public var isWidget: Bool {
		switch self {
		case .chart, .progress, .table, .callout: true
		default: false
		}
	}
}

extension ContentNode: Codable {
	private enum CodingKeys: String, CodingKey {
		case id, type, text, items, attribution, value, label, columns
	}

	public init(from decoder: Decoder) throws {
		let container = try decoder.container(keyedBy: CodingKeys.self)
		let id = try container.decode(String.self, forKey: .id)
		let type = try container.decode(String.self, forKey: .type)
		switch type {
		case "heading":
			self = .heading(id: id, text: try container.decode(RichText.self, forKey: .text))
		case "paragraph":
			self = .paragraph(id: id, text: try container.decode(RichText.self, forKey: .text))
		case "bullets":
			self = .bullets(id: id, items: try container.decode([ListItem].self, forKey: .items))
		case "quote":
			self = .quote(
				id: id,
				text: try container.decode(RichText.self, forKey: .text),
				attribution: try container.decodeIfPresent(String.self, forKey: .attribution)
			)
		case "stat":
			self = .stat(
				id: id,
				value: try container.decode(String.self, forKey: .value),
				label: try container.decode(String.self, forKey: .label)
			)
		case "steps":
			self = .steps(id: id, items: try container.decode([Step].self, forKey: .items))
		case "columns":
			self = .columns(id: id, columns: try container.decode([Column].self, forKey: .columns))
		case "image":
			self = .image(try ImageNode(from: decoder))
		case "chart":
			self = .chart(try ChartNode(from: decoder))
		case "progress":
			self = .progress(try ProgressNode(from: decoder))
		case "table":
			self = .table(try TableNode(from: decoder))
		case "callout":
			self = .callout(try CalloutNode(from: decoder))
		default:
			self = .unknown(id: id, type: type)
		}
	}

	public func encode(to encoder: Encoder) throws {
		var container = encoder.container(keyedBy: CodingKeys.self)
		switch self {
		case .heading(let id, let text):
			try container.encode(id, forKey: .id)
			try container.encode("heading", forKey: .type)
			try container.encode(text, forKey: .text)
		case .paragraph(let id, let text):
			try container.encode(id, forKey: .id)
			try container.encode("paragraph", forKey: .type)
			try container.encode(text, forKey: .text)
		case .bullets(let id, let items):
			try container.encode(id, forKey: .id)
			try container.encode("bullets", forKey: .type)
			try container.encode(items, forKey: .items)
		case .quote(let id, let text, let attribution):
			try container.encode(id, forKey: .id)
			try container.encode("quote", forKey: .type)
			try container.encode(text, forKey: .text)
			try container.encodeIfPresent(attribution, forKey: .attribution)
		case .stat(let id, let value, let label):
			try container.encode(id, forKey: .id)
			try container.encode("stat", forKey: .type)
			try container.encode(value, forKey: .value)
			try container.encode(label, forKey: .label)
		case .steps(let id, let items):
			try container.encode(id, forKey: .id)
			try container.encode("steps", forKey: .type)
			try container.encode(items, forKey: .items)
		case .columns(let id, let columns):
			try container.encode(id, forKey: .id)
			try container.encode("columns", forKey: .type)
			try container.encode(columns, forKey: .columns)
		case .image(let node):
			try node.encode(to: encoder)
			try container.encode("image", forKey: .type)
		case .chart(let node):
			try node.encode(to: encoder)
			try container.encode("chart", forKey: .type)
		case .progress(let node):
			try node.encode(to: encoder)
			try container.encode("progress", forKey: .type)
		case .table(let node):
			try node.encode(to: encoder)
			try container.encode("table", forKey: .type)
		case .callout(let node):
			try node.encode(to: encoder)
			try container.encode("callout", forKey: .type)
		case .unknown(let id, let type):
			try container.encode(id, forKey: .id)
			try container.encode(type, forKey: .type)
		}
	}
}
