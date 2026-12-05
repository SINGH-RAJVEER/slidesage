import Charts
import SlideSageKit
import SwiftUI

/// A data widget: chart, meters, table, or callout. Series colors mark data
/// only; labels and values use the theme's text colors.
struct WidgetView: View {
	let node: ContentNode
	let style: CardStyle

	var body: some View {
		switch node {
		case .chart(let chart):
			ChartWidget(chart: chart, style: style)
		case .progress(let progress):
			VStack(alignment: .leading, spacing: 14) {
				ForEach(progress.items) { meter in
					VStack(alignment: .leading, spacing: 6) {
						HStack {
							Text(meter.label).foregroundStyle(style.body)
							Spacer()
							Text("\(Int(meter.value.rounded()))%").foregroundStyle(style.heading).monospacedDigit()
						}
						.font(style.bodyFont(16))
						GeometryReader { proxy in
							ZStack(alignment: .leading) {
								Capsule().fill(style.rule)
								Capsule()
									.fill(style.accent)
									.frame(width: proxy.size.width * min(max(meter.value, 0), 100) / 100)
							}
						}
						.frame(height: 10)
					}
				}
			}
		case .table(let table):
			Grid(alignment: .leading, horizontalSpacing: 16, verticalSpacing: 8) {
				GridRow {
					ForEach(Array(table.columns.enumerated()), id: \.offset) { _, heading in
						Text(heading).font(style.headingFont(16)).foregroundStyle(style.heading)
					}
				}
				Divider().overlay(style.rule)
				ForEach(table.rows) { row in
					GridRow {
						ForEach(Array(row.cells.enumerated()), id: \.offset) { _, cell in
							Text(cell).font(style.bodyFont(15)).foregroundStyle(style.body)
						}
					}
				}
			}
			.minimumScaleFactor(0.6)
		case .callout(let callout):
			HStack(alignment: .top, spacing: 12) {
				Image(systemName: icon(callout.tone))
					.foregroundStyle(color(callout.tone))
					.accessibilityLabel(callout.tone.rawValue.capitalized)
				Text(callout.text.attributed)
					.font(style.bodyFont(18))
					.foregroundStyle(style.body)
			}
			.padding(16)
			.frame(maxWidth: .infinity, alignment: .leading)
			.overlay(alignment: .leading) {
				Rectangle().fill(color(callout.tone)).frame(width: 4)
			}
		default:
			EmptyView()
		}
	}

	private func icon(_ tone: CalloutTone) -> String {
		switch tone {
		case .note: "info.circle.fill"
		case .positive: "checkmark.circle.fill"
		case .caution: "exclamationmark.triangle.fill"
		}
	}

	private func color(_ tone: CalloutTone) -> Color {
		switch tone {
		case .note: style.accent
		case .positive: style.positive
		case .caution: style.caution
		}
	}
}

private struct ChartPoint: Identifiable {
	let id: String
	let category: String
	let series: String
	let seriesIndex: Int
	let value: Double
}

private struct ChartWidget: View {
	let chart: ChartNode
	let style: CardStyle

	private var points: [ChartPoint] {
		chart.series.enumerated().flatMap { seriesIndex, series in
			zip(chart.categories, series.values).map { category, value in
				ChartPoint(id: "\(series.id)-\(category)", category: category, series: series.name, seriesIndex: seriesIndex, value: value)
			}
		}
	}

	private var colorDomain: [String] {
		switch chart.kind {
		case .pie, .donut: chart.categories
		default: chart.series.map(\.name)
		}
	}

	var body: some View {
		VStack(alignment: .leading, spacing: 8) {
			Chart(points) { point in
				mark(point)
			}
			.chartForegroundStyleScale(domain: colorDomain, range: colorDomain.indices.map(style.seriesColor))
			.chartLegend(chart.series.count > 1 || chart.kind == .pie || chart.kind == .donut ? .visible : .hidden)
			.chartXAxis { AxisMarks { _ in AxisValueLabel().foregroundStyle(style.body) } }
			.chartYAxis {
				AxisMarks { value in
					AxisGridLine().foregroundStyle(style.rule)
					AxisValueLabel {
						if let number = value.as(Double.self) {
							Text(format(number)).foregroundStyle(style.muted)
						}
					}
				}
			}
			if let caption = chart.caption {
				Text(caption).font(style.bodyFont(13)).foregroundStyle(style.muted)
			}
		}
		.accessibilityElement(children: .ignore)
		.accessibilityLabel(summary)
	}

	@ChartContentBuilder
	private func mark(_ point: ChartPoint) -> some ChartContent {
		switch chart.kind {
		case .column:
			BarMark(x: .value("Category", point.category), y: .value("Value", point.value))
				.foregroundStyle(by: .value("Series", point.series))
				.position(by: .value("Series", point.series))
		case .stackedColumn:
			BarMark(x: .value("Category", point.category), y: .value("Value", point.value))
				.foregroundStyle(by: .value("Series", point.series))
		case .bar:
			BarMark(x: .value("Value", point.value), y: .value("Category", point.category))
				.foregroundStyle(by: .value("Series", point.series))
				.position(by: .value("Series", point.series))
		case .line:
			LineMark(x: .value("Category", point.category), y: .value("Value", point.value))
				.foregroundStyle(by: .value("Series", point.series))
				.symbol(by: .value("Series", point.series))
		case .area:
			AreaMark(x: .value("Category", point.category), y: .value("Value", point.value))
				.foregroundStyle(by: .value("Series", point.series))
		case .pie:
			SectorMark(angle: .value("Value", point.value))
				.foregroundStyle(by: .value("Category", point.category))
		case .donut:
			SectorMark(angle: .value("Value", point.value), innerRadius: .ratio(0.55))
				.foregroundStyle(by: .value("Category", point.category))
		}
	}

	private func format(_ value: Double) -> String {
		"\(chart.prefix ?? "")\(value.formatted(.number.notation(.compactName)))\(chart.suffix ?? "")"
	}

	/// The data read aloud in place of the drawing.
	private var summary: String {
		chart.series.map { series in
			let values = zip(chart.categories, series.values).map { "\($0) \(format($1))" }
			return "\(series.name): \(values.joined(separator: ", "))"
		}
		.joined(separator: ". ")
	}
}
