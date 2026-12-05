import SlideSageKit
import SwiftUI

/// One text node in card coordinates. `prominent` enlarges type on title,
/// statement, quote, and cover cards.
struct NodeView: View {
	let node: ContentNode
	let style: CardStyle
	let prominent: Bool

	var body: some View {
		switch node {
		case .heading(_, let text):
			Text(text.attributed)
				.font(style.headingFont(prominent ? 52 : 36))
				.foregroundStyle(style.heading)
				.minimumScaleFactor(0.5)
				.accessibilityAddTraits(.isHeader)
		case .paragraph(_, let text):
			Text(text.attributed)
				.font(style.bodyFont(prominent ? 26 : 22))
				.foregroundStyle(style.body)
				.minimumScaleFactor(0.5)
		case .bullets(_, let items):
			VStack(alignment: .leading, spacing: 12) {
				ForEach(items) { item in
					HStack(alignment: .firstTextBaseline, spacing: 12) {
						Circle().fill(style.accent).frame(width: 8, height: 8)
						Text(item.text.attributed)
							.font(style.bodyFont(22))
							.foregroundStyle(style.body)
					}
				}
			}
			.minimumScaleFactor(0.5)
		case .quote(_, let text, let attribution):
			VStack(alignment: .leading, spacing: 16) {
				Text(text.attributed)
					.font(style.headingFont(prominent ? 40 : 30).italic())
					.foregroundStyle(style.heading)
				if let attribution {
					Text("— \(attribution)")
						.font(style.bodyFont(20))
						.foregroundStyle(style.muted)
				}
			}
			.padding(.leading, 24)
			.overlay(alignment: .leading) {
				Rectangle().fill(style.accent).frame(width: 4)
			}
			.minimumScaleFactor(0.5)
		case .stat(_, let value, let label):
			VStack(alignment: .leading, spacing: 6) {
				Text(value)
					.font(style.headingFont(56))
					.foregroundStyle(style.accent)
				Text(label)
					.font(style.bodyFont(18))
					.foregroundStyle(style.body)
			}
			.frame(maxWidth: .infinity, alignment: .leading)
			.minimumScaleFactor(0.5)
		case .steps(_, let items):
			HStack(alignment: .top, spacing: 20) {
				ForEach(Array(items.enumerated()), id: \.element.id) { index, step in
					VStack(alignment: .leading, spacing: 8) {
						Text("\(index + 1)")
							.font(style.headingFont(28))
							.foregroundStyle(style.accent)
						Text(step.title)
							.font(style.headingFont(20))
							.foregroundStyle(style.heading)
						if let detail = step.detail {
							Text(detail.attributed)
								.font(style.bodyFont(16))
								.foregroundStyle(style.body)
						}
					}
					.frame(maxWidth: .infinity, alignment: .topLeading)
				}
			}
			.minimumScaleFactor(0.5)
		case .columns(_, let columns):
			HStack(alignment: .top, spacing: 32) {
				ForEach(columns) { column in
					VStack(alignment: .leading, spacing: 12) {
						Text(column.heading)
							.font(style.headingFont(24))
							.foregroundStyle(style.heading)
						Rectangle().fill(style.rule).frame(height: 1)
						ForEach(column.items) { item in
							Text(item.text.attributed)
								.font(style.bodyFont(18))
								.foregroundStyle(style.body)
						}
					}
					.frame(maxWidth: .infinity, alignment: .topLeading)
				}
			}
			.minimumScaleFactor(0.5)
		case .image, .chart, .progress, .table, .callout, .unknown:
			// Images and widgets are placed by the card layout; unknown nodes are skipped.
			EmptyView()
		}
	}
}
