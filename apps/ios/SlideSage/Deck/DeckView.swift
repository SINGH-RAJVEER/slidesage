import SlideSageKit
import SwiftUI

/// Loads a presentation's current document and pages through its cards.
struct DeckView: View {
	let presentation: PresentationSummary

	@Environment(AppModel.self) private var model
	@Environment(\.accessibilityReduceMotion) private var reduceMotion
	@Environment(\.verticalSizeClass) private var verticalSizeClass
	@State private var response: DocumentResponse?
	@State private var failure: String?
	@State private var selection = 0
	@State private var notesCard: Card?

	var body: some View {
		Group {
			if let response {
				deck(response)
			} else if let failure {
				ContentUnavailableView {
					Label("Couldn't open this presentation", systemImage: "exclamationmark.triangle")
				} description: {
					Text(failure)
				} actions: {
					Button("Try again") { Task { await load() } }
						.slideActionStyle()
				}
			} else {
				ProgressView()
					.frame(maxWidth: .infinity, maxHeight: .infinity)
			}
		}
		.frame(maxWidth: .infinity, maxHeight: .infinity)
		.background { StudioBackdrop(accent: backdropAccent) }
		.navigationTitle(response?.document.title ?? presentation.displayTitle)
		.navigationBarTitleDisplayMode(.inline)
		.task { await load() }
		.sheet(item: $notesCard) { card in
			NavigationStack {
				ScrollView {
					Text(card.notes ?? "")
						.frame(maxWidth: 640, alignment: .leading)
						.padding(24)
						.frame(maxWidth: .infinity)
				}
				.navigationTitle("Speaker notes")
				.navigationBarTitleDisplayMode(.inline)
				.toolbar {
					ToolbarItem(placement: .confirmationAction) {
						Button("Done") { notesCard = nil }
					}
				}
			}
			.presentationDetents([.medium, .large])
			.presentationDragIndicator(.visible)
		}
	}

	private var backdropAccent: Color {
		guard let response else { return StudioPalette.iceBlue }
		let theme = CardThemes.theme(response.document.theme)
		return Color(hex: theme.palette.accent)
	}

	@ViewBuilder
	private func deck(_ response: DocumentResponse) -> some View {
		let cards = response.document.orderedCards
		if cards.isEmpty {
			ContentUnavailableView("No cards", systemImage: "rectangle.on.rectangle")
		} else {
			let style = CardStyle(theme: response.document.theme)
			let assets = AssetSource(api: model.api, presentationID: presentation.id, assets: response.assets)
			TabView(selection: $selection) {
				ForEach(Array(cards.enumerated()), id: \.element.id) { index, card in
					page(card, style: style, assets: assets)
						.tag(index)
				}
			}
			.tabViewStyle(.page(indexDisplayMode: .never))
			.safeAreaInset(edge: .bottom, spacing: 0) {
				controls(for: cards)
					.padding(.horizontal, 20)
					.padding(.vertical, 8)
			}
		}
	}

	private func page(_ card: Card, style: CardStyle, assets: AssetSource) -> some View {
		VStack(alignment: .leading, spacing: 16) {
			CardView(card: card, style: style, assets: assets)
				.clipShape(RoundedRectangle(cornerRadius: 12))
				.shadow(color: .black.opacity(0.2), radius: 16, y: 8)

			if verticalSizeClass != .compact, !card.takeaway.isEmpty {
				Text(card.takeaway)
					.font(.subheadline)
					.foregroundStyle(.secondary)
					.lineLimit(3)
					.accessibilityHidden(true)
			}
		}
		.frame(maxWidth: 960)
		.padding(.horizontal, 20)
		.padding(.vertical, 8)
		.frame(maxWidth: .infinity, maxHeight: .infinity)
	}

	private func controls(for cards: [Card]) -> some View {
		HStack(spacing: 12) {
			HStack(spacing: 4) {
				pageButton("Previous card", icon: "chevron.backward", target: selection - 1, count: cards.count)

				Text("\(selection + 1) / \(cards.count)")
					.font(.subheadline.weight(.semibold))
					.monospacedDigit()
					.accessibilityLabel("Card \(selection + 1) of \(cards.count)")

				pageButton("Next card", icon: "chevron.forward", target: selection + 1, count: cards.count)
			}
			.padding(4)
			.slideControlGlass()

			if cards.indices.contains(selection), let notes = cards[selection].notes, !notes.isEmpty {
				Button {
					notesCard = cards[selection]
				} label: {
					Label("Speaker notes", systemImage: "text.bubble")
						.labelStyle(.iconOnly)
						.frame(minWidth: 28, minHeight: 28)
				}
				.buttonBorderShape(.capsule)
				.controlSize(.large)
				.slideActionStyle()
			}
		}
		.frame(maxWidth: .infinity)
	}

	private func pageButton(_ title: String, icon: String, target: Int, count: Int) -> some View {
		let canMove = (0..<count).contains(target)
		return Button {
			withAnimation(reduceMotion ? nil : .easeInOut(duration: 0.25)) {
				selection = target
			}
		} label: {
			Label(title, systemImage: icon)
				.labelStyle(.iconOnly)
				.font(.body.weight(.semibold))
				.foregroundStyle(canMove ? Color.primary : Color.secondary.opacity(0.5))
				.frame(width: 44, height: 44)
				.contentShape(Rectangle())
		}
		.buttonStyle(.plain)
		.disabled(!canMove)
	}

	private func load() async {
		guard response == nil else { return }
		failure = nil
		do {
			response = try await model.api.document(presentationID: presentation.id)
		} catch is CancellationError {
		} catch {
			failure = error.localizedDescription
			model.handle(error)
		}
	}
}
