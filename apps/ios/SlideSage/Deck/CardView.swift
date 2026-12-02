import SlideSageKit
import SwiftUI

/// One card drawn on a fixed 960 by 540 canvas and scaled to fit, so every
/// card keeps the 16:9 proportions the web and PPTX renderers use.
struct CardView: View {
	static let canvas = CGSize(width: 960, height: 540)

	let card: Card
	let style: CardStyle
	let assets: AssetSource

	var body: some View {
		GeometryReader { proxy in
			let scale = min(proxy.size.width / Self.canvas.width, proxy.size.height / Self.canvas.height)
			content
				.frame(width: Self.canvas.width, height: Self.canvas.height)
				.background(style.surface)
				.environment(\.colorScheme, style.colorScheme)
				.scaleEffect(scale, anchor: .topLeading)
				.frame(width: Self.canvas.width * scale, height: Self.canvas.height * scale, alignment: .topLeading)
				.frame(maxWidth: .infinity, maxHeight: .infinity)
		}
		.aspectRatio(Self.canvas.width / Self.canvas.height, contentMode: .fit)
		.accessibilityElement(children: .contain)
		.accessibilityLabel(card.takeaway)
	}

	private var image: ImageNode? {
		card.nodes.lazy.compactMap { node -> ImageNode? in
			if case .image(let image) = node { return image }
			return nil
		}.first
	}

	private var textNodes: [ContentNode] {
		card.nodes.filter { node in
			if case .image = node { return false }
			return !node.isWidget
		}
	}

	private var widgets: [ContentNode] {
		card.nodes.filter(\.isWidget)
	}

	@ViewBuilder
	private var content: some View {
		switch card.layout {
		case .cover:
			cover
		case .imageLeft:
			split(imageLeading: true)
		case .imageRight:
			split(imageLeading: false)
		case .title, .statement, .quote:
			VStack(alignment: .leading, spacing: 20) {
				nodes(textNodes, prominent: true)
			}
			.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
			.padding(64)
		case .stats:
			VStack(alignment: .leading, spacing: 28) {
				nodes(textNodes.filter { !$0.isStat }, prominent: false)
				HStack(alignment: .top, spacing: 32) {
					nodes(textNodes.filter(\.isStat), prominent: false)
				}
			}
			.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
			.padding(56)
		case .chart, .table:
			widgetCard
		case .dashboard:
			dashboard
		default:
			VStack(alignment: .leading, spacing: 20) {
				nodes(textNodes, prominent: false)
				ForEach(widgets) { WidgetView(node: $0, style: style) }
			}
			.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
			.padding(56)
		}
	}

	private func nodes(_ nodes: [ContentNode], prominent: Bool) -> some View {
		ForEach(nodes) { node in
			NodeView(node: node, style: style, prominent: prominent)
		}
	}

	private var cover: some View {
		ZStack(alignment: .bottomLeading) {
			if let image {
				AssetImage(node: image, assets: assets, style: style)
				LinearGradient(colors: [.clear, .black.opacity(0.7)], startPoint: .center, endPoint: .bottom)
			}
			VStack(alignment: .leading, spacing: 16) {
				ForEach(textNodes) { node in
					NodeView(node: node, style: image == nil ? style : style.overPhoto(), prominent: true)
				}
			}
			.padding(56)
		}
	}

	private func split(imageLeading: Bool) -> some View {
		HStack(spacing: 0) {
			if imageLeading, let image {
				AssetImage(node: image, assets: assets, style: style).frame(width: 420)
			}
			VStack(alignment: .leading, spacing: 18) {
				nodes(textNodes, prominent: false)
			}
			.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
			.padding(48)
			if !imageLeading, let image {
				AssetImage(node: image, assets: assets, style: style).frame(width: 420)
			}
		}
	}

	/// A chart or table card: the widget beside the text at its size's share of
	/// the width, or above the text when it is full width or alone.
	private var widgetCard: some View {
		let heading = textNodes.filter(\.isHeading)
		let text = textNodes.filter { !$0.isHeading }
		let widget = widgets.first
		let fraction = widget?.widgetSize.besideTextFraction ?? 1
		return VStack(alignment: .leading, spacing: 20) {
			nodes(heading, prominent: false)
			if text.isEmpty || fraction >= 1 {
				if let widget { WidgetView(node: widget, style: style) }
				nodes(text, prominent: false)
			} else {
				HStack(alignment: .top, spacing: 32) {
					VStack(alignment: .leading, spacing: 16) { nodes(text, prominent: false) }
						.frame(width: (Self.canvas.width - 112 - 32) * (1 - fraction), alignment: .leading)
					if let widget { WidgetView(node: widget, style: style) }
				}
			}
		}
		.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
		.padding(56)
	}

	/// Two to four widgets packed into twelve-column rows by size.
	private var dashboard: some View {
		VStack(alignment: .leading, spacing: 20) {
			nodes(textNodes, prominent: false)
			ForEach(Array(widgetRows.enumerated()), id: \.offset) { _, row in
				HStack(alignment: .top, spacing: Self.dashboardGap) {
					ForEach(row) { node in
						WidgetView(node: node, style: style)
							.frame(width: Self.dashboardWidth(span: node.widgetSize.span), alignment: .topLeading)
					}
				}
			}
		}
		.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
		.padding(Self.dashboardPadding)
	}

	private static let dashboardPadding: CGFloat = 48
	private static let dashboardGap: CGFloat = 20

	/// A widget's width from its share of a twelve-column row, with the gaps a
	/// full row of the smallest widgets would need taken out first.
	private static func dashboardWidth(span: Int) -> CGFloat {
		let inner = canvas.width - dashboardPadding * 2
		let columnWidth = (inner - dashboardGap * 2) / 12
		return columnWidth * CGFloat(span) + dashboardGap * CGFloat(span / 4 - 1)
	}

	private var widgetRows: [[ContentNode]] {
		var rows: [[ContentNode]] = []
		var span = 0
		for widget in widgets {
			let next = widget.widgetSize.span
			if rows.isEmpty || span + next > 12 {
				rows.append([widget])
				span = next
			} else {
				rows[rows.count - 1].append(widget)
				span += next
			}
		}
		return rows
	}
}

extension ContentNode {
	var isHeading: Bool {
		if case .heading = self { return true }
		return false
	}

	var isStat: Bool {
		if case .stat = self { return true }
		return false
	}

	/// The widget's size, defaulting as `libs/cards` does when unset.
	var widgetSize: WidgetSize {
		switch self {
		case .chart(let node): node.size ?? .large
		case .table(let node): node.size ?? .large
		case .progress(let node): node.size ?? .medium
		case .callout(let node): node.size ?? .medium
		default: .full
		}
	}
}

extension WidgetSize {
	/// Columns of a twelve-column dashboard row.
	var span: Int {
		switch self {
		case .small: 4
		case .medium: 6
		case .large: 8
		case .full: 12
		}
	}

	/// Share of the card's width beside text; `full` sits above the text.
	var besideTextFraction: CGFloat {
		switch self {
		case .small: 1.0 / 3
		case .medium: 1.0 / 2
		case .large: 2.0 / 3
		case .full: 1
		}
	}
}
