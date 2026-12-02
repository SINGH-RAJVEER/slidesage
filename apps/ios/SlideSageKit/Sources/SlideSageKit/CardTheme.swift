import Foundation

/// Colors and font names for one card theme, read from `themes.json`.
///
/// `Resources/themes.json` is a copy of `apps/api/internal/cards/data/themes.json`,
/// which `generate.ts` writes from `libs/cards/src/themes.ts`. A test fails when
/// the copy drifts, so refresh it after changing a theme.
public struct CardTheme: Decodable, Equatable, Sendable {
	public var palette: Palette
	public var chart: ChartPalette
	public var fonts: Fonts

	public struct Palette: Decodable, Equatable, Sendable {
		public var surface: String
		public var heading: String
		public var body: String
		public var muted: String
		public var accent: String
		public var rule: String
	}

	public struct ChartPalette: Decodable, Equatable, Sendable {
		/// Series colors, assigned in order and never cycled.
		public var series: [String]
		public var positive: String
		public var caution: String
	}

	/// Native font names, such as "Arial" or "Space Grotesk".
	public struct Fonts: Decodable, Equatable, Sendable {
		public var heading: String
		public var body: String
	}

	/// Whether the surface is dark, by its relative luminance.
	public var isDark: Bool {
		guard let rgb = RGB(hex: palette.surface) else { return true }
		return rgb.luminance < 0.4
	}
}

public enum CardThemes {
	private struct File: Decodable {
		var themes: [String: CardTheme]
	}

	/// Every theme keyed by ID.
	public static let all: [String: CardTheme] = {
		guard
			let url = Bundle.module.url(forResource: "themes", withExtension: "json"),
			let data = try? Data(contentsOf: url),
			let file = try? JSONDecoder().decode(File.self, from: data)
		else {
			return [:]
		}
		return file.themes
	}()

	/// The named theme, or slate when the name is unknown.
	public static func theme(_ id: ThemeID) -> CardTheme {
		all[id.rawValue] ?? all[ThemeID.slate.rawValue] ?? fallback
	}

	private static let fallback = CardTheme(
		palette: .init(
			surface: "#1b2130",
			heading: "#ffffff",
			body: "#d1d3d6",
			muted: "#82858d",
			accent: "#7dd3fc",
			rule: "#323745"
		),
		chart: .init(
			series: ["#3987e5", "#d95926", "#199e70", "#c98500", "#d55181", "#008300"],
			positive: "#0ca30c",
			caution: "#fab219"
		),
		fonts: .init(heading: "Arial", body: "Arial")
	)
}

/// An sRGB color parsed from `#rrggbb`, with channels from 0 to 1.
public struct RGB: Equatable, Sendable {
	public var red: Double
	public var green: Double
	public var blue: Double

	public init?(hex: String) {
		var digits = Substring(hex)
		if digits.hasPrefix("#") { digits = digits.dropFirst() }
		guard digits.count == 6, let value = UInt32(digits, radix: 16) else { return nil }
		red = Double((value >> 16) & 0xff) / 255
		green = Double((value >> 8) & 0xff) / 255
		blue = Double(value & 0xff) / 255
	}

	/// WCAG relative luminance.
	public var luminance: Double {
		func linear(_ channel: Double) -> Double {
			channel <= 0.03928 ? channel / 12.92 : pow((channel + 0.055) / 1.055, 2.4)
		}
		return 0.2126 * linear(red) + 0.7152 * linear(green) + 0.0722 * linear(blue)
	}
}
