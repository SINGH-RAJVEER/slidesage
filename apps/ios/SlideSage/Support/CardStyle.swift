import SlideSageKit
import SwiftUI

extension Color {
	/// A color from `#rrggbb`, or magenta so a bad value is obvious.
	init(hex: String) {
		if let rgb = RGB(hex: hex) {
			self.init(.sRGB, red: rgb.red, green: rgb.green, blue: rgb.blue)
		} else {
			self = .pink
		}
	}
}

/// SwiftUI colors and fonts for one card theme.
///
/// Theme fonts are not bundled yet, so each maps to the closest system design:
/// serif faces to `.serif`, monospace faces to `.monospaced`, the rest to the
/// default sans-serif.
struct CardStyle {
	var surface: Color
	var heading: Color
	var body: Color
	var muted: Color
	var accent: Color
	var rule: Color
	var series: [Color]
	var positive: Color
	var caution: Color
	var headingDesign: Font.Design
	var bodyDesign: Font.Design
	var colorScheme: ColorScheme

	init(theme id: ThemeID) {
		let theme = CardThemes.theme(id)
		surface = Color(hex: theme.palette.surface)
		heading = Color(hex: theme.palette.heading)
		body = Color(hex: theme.palette.body)
		muted = Color(hex: theme.palette.muted)
		accent = Color(hex: theme.palette.accent)
		rule = Color(hex: theme.palette.rule)
		series = theme.chart.series.map(Color.init(hex:))
		positive = Color(hex: theme.chart.positive)
		caution = Color(hex: theme.chart.caution)
		headingDesign = Self.design(for: theme.fonts.heading)
		bodyDesign = Self.design(for: theme.fonts.body)
		colorScheme = theme.isDark ? .dark : .light
	}

	func headingFont(_ size: CGFloat) -> Font {
		.system(size: size, weight: .bold, design: headingDesign)
	}

	func bodyFont(_ size: CGFloat) -> Font {
		.system(size: size, weight: .regular, design: bodyDesign)
	}

	/// Light text for content laid over a darkened photo.
	func overPhoto() -> CardStyle {
		var style = self
		style.heading = .white
		style.body = .white.opacity(0.9)
		style.muted = .white.opacity(0.7)
		style.colorScheme = .dark
		return style
	}

	func seriesColor(_ index: Int) -> Color {
		series.isEmpty ? accent : series[index % series.count]
	}

	private static func design(for face: String) -> Font.Design {
		switch face {
		case "Georgia", "Fraunces": .serif
		case "IBM Plex Mono": .monospaced
		default: .default
		}
	}
}

extension Array where Element == TextRun {
	/// Rich text as an attributed string, keeping bold and italic runs.
	var attributed: AttributedString {
		var result = AttributedString()
		for run in self {
			var part = AttributedString(run.text)
			var intent: InlinePresentationIntent = []
			if run.bold { intent.insert(.stronglyEmphasized) }
			if run.italic { intent.insert(.emphasized) }
			if !intent.isEmpty { part.inlinePresentationIntent = intent }
			result += part
		}
		return result
	}
}
