import SwiftUI

enum StudioPalette {
	static let iceBlue = Color(hex: "#8fb8ff")

	static func tint(for scheme: ColorScheme) -> Color {
		scheme == .dark ? Color(hex: "#a8c8ff") : Color(hex: "#275492")
	}
}

/// The same stacked pages frame the sign-in wordmark and the latest deck.
struct SlideStack: View {
	var body: some View {
		GeometryReader { geometry in
			let width = geometry.size.width
			let height = geometry.size.height
			ZStack {
				sheet(width: width, height: height, angle: -25, x: -0.10, y: -0.08)
				sheet(width: width, height: height, angle: -16, x: 0.00, y: 0.00)
				sheet(width: width, height: height, angle: -5, x: 0.13, y: 0.10)
			}
			.frame(maxWidth: .infinity, maxHeight: .infinity)
		}
		.accessibilityHidden(true)
	}

	private func sheet(width: CGFloat, height: CGFloat, angle: Double, x: CGFloat, y: CGFloat) -> some View {
		let shape = RoundedRectangle(cornerRadius: 12)
		return shape
			.fill(
				LinearGradient(
					colors: [Color(hex: "#a8c8ff").opacity(0.42), Color(hex: "#a8c8ff").opacity(0.04)],
					startPoint: .topLeading,
					endPoint: .bottomTrailing
				)
			)
			.overlay { shape.strokeBorder(Color(hex: "#d9e6ff").opacity(0.48), lineWidth: 1) }
			.frame(width: width * 0.75, height: height * 0.68)
			.rotationEffect(.degrees(angle))
			.offset(x: width * x, y: height * y)
	}
}

struct StudioBackdrop: View {
	@Environment(\.colorScheme) private var colorScheme

	var accent: Color = StudioPalette.iceBlue

	var body: some View {
		let isDark = colorScheme == .dark
		let base = Color(hex: isDark ? "#161b27" : "#f3f6fc")
		base.overlay(alignment: .topTrailing) {
			RadialGradient(
				colors: [accent.opacity(isDark ? 0.24 : 0.18), base.opacity(0)],
				center: UnitPoint(x: 0.88, y: 0.20),
				startRadius: 12,
				endRadius: 480
			)
		}
		.ignoresSafeArea()
		.accessibilityHidden(true)
	}
}

extension View {
	@ViewBuilder
	func slideActionStyle(prominent: Bool = false) -> some View {
		if #available(iOS 26, *) {
			if prominent {
				buttonStyle(.glassProminent)
			} else {
				buttonStyle(.glass)
			}
		} else if prominent {
			buttonStyle(.borderedProminent)
		} else {
			buttonStyle(.bordered)
		}
	}

	@ViewBuilder
	func slideControlGlass() -> some View {
		if #available(iOS 26, *) {
			glassEffect(.regular, in: Capsule())
		} else {
			background(.regularMaterial, in: Capsule())
		}
	}
}
