import SlideSageKit
import SwiftUI

/// Loads a presentation's current document and pages through its cards.
struct DeckView: View {
	let presentation: PresentationSummary

	@Environment(AppModel.self) private var model
	@State private var response: DocumentResponse?
	@State private var failure: String?
	@State private var selection = 0
	@State private var showingNotes = false

	var body: some View {
		Group {
			if let response {
				deck(response)
			} else if let failure {
				ContentUnavailableView("Couldn't open this presentation", systemImage: "exclamationmark.triangle", description: Text(failure))
			} else {
				ProgressView()
			}
		}
		.navigationTitle(response?.document.title ?? presentation.title)
		.navigationBarTitleDisplayMode(.inline)
		.task { await load() }
	}

	@ViewBuilder
	private func deck(_ response: DocumentResponse) -> some View {
		let cards = response.document.orderedCards
		let style = CardStyle(theme: response.document.theme)
		let assets = AssetSource(api: model.api, presentationID: presentation.id, assets: response.assets)
		VStack(spacing: 16) {
			TabView(selection: $selection) {
				ForEach(Array(cards.enumerated()), id: \.element.id) { index, card in
					CardView(card: card, style: style, assets: assets)
						.clipShape(RoundedRectangle(cornerRadius: 12))
						.shadow(color: .black.opacity(0.15), radius: 8, y: 2)
						.padding(.horizontal)
						.tag(index)
				}
			}
			.tabViewStyle(.page(indexDisplayMode: .never))

			HStack {
				Text("\(selection + 1) of \(cards.count)")
					.monospacedDigit()
					.foregroundStyle(.secondary)
				Spacer()
				if cards.indices.contains(selection), let notes = cards[selection].notes, !notes.isEmpty {
					Button("Speaker notes") { showingNotes = true }
				}
			}
			.padding(.horizontal)
		}
		.padding(.vertical)
		.sheet(isPresented: $showingNotes) {
			if cards.indices.contains(selection) {
				NavigationStack {
					ScrollView {
						Text(cards[selection].notes ?? "")
							.frame(maxWidth: .infinity, alignment: .leading)
							.padding()
					}
					.navigationTitle("Speaker notes")
					.navigationBarTitleDisplayMode(.inline)
				}
				.presentationDetents([.medium, .large])
			}
		}
	}

	private func load() async {
		guard response == nil else { return }
		do {
			response = try await model.api.document(presentationID: presentation.id)
		} catch is CancellationError {
		} catch {
			failure = error.localizedDescription
			model.handle(error)
		}
	}
}
