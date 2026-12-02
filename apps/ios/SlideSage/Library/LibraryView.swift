import SlideSageKit
import SwiftUI

/// The signed-in user's presentations, newest first, loaded a page at a time.
struct LibraryView: View {
	let user: User

	@Environment(AppModel.self) private var model
	@State private var presentations: [PresentationSummary] = []
	@State private var hasMore = true
	@State private var loading = false
	@State private var failure: String?

	private let pageSize = 20

	var body: some View {
		NavigationStack {
			List {
				ForEach(presentations) { presentation in
					row(presentation)
						.onAppear {
							if presentation.id == presentations.last?.id {
								Task { await loadMore() }
							}
						}
				}
				if loading {
					HStack {
						Spacer()
						ProgressView()
						Spacer()
					}
				}
			}
			.overlay {
				if presentations.isEmpty, !loading {
					if let failure {
						ContentUnavailableView("Couldn't load presentations", systemImage: "exclamationmark.triangle", description: Text(failure))
					} else if !hasMore {
						ContentUnavailableView("No presentations yet", systemImage: "rectangle.on.rectangle", description: Text("Presentations you generate on slidesage.app appear here."))
					}
				}
			}
			.navigationTitle("Presentations")
			.navigationDestination(for: PresentationSummary.self) { DeckView(presentation: $0) }
			.toolbar {
				ToolbarItem(placement: .topBarTrailing) {
					Menu {
						Text(user.email)
						Text("\(user.slideTokens, format: .number.precision(.fractionLength(0...1))) points")
						Button("Sign out", role: .destructive) { model.signOut() }
					} label: {
						Image(systemName: "person.crop.circle")
					}
				}
			}
			.refreshable { await reload() }
			.task { await reload() }
		}
	}

	@ViewBuilder
	private func row(_ presentation: PresentationSummary) -> some View {
		let content = VStack(alignment: .leading, spacing: 4) {
			Text(presentation.title.isEmpty ? presentation.prompt : presentation.title)
				.font(.headline)
				.lineLimit(2)
			HStack(spacing: 6) {
				Text("\(presentation.slideCount) cards")
				Text(presentation.updatedAt, style: .relative)
				switch presentation.status {
				case .generating: Label("Generating", systemImage: "hourglass")
				case .failed: Label("Failed", systemImage: "exclamationmark.circle").foregroundStyle(.red)
				default: EmptyView()
				}
			}
			.font(.caption)
			.foregroundStyle(.secondary)
		}
		if presentation.status == .ready {
			NavigationLink(value: presentation) { content }
		} else {
			content
		}
	}

	private func reload() async {
		hasMore = true
		await load(offset: 0)
	}

	private func loadMore() async {
		guard hasMore, !loading else { return }
		await load(offset: presentations.count)
	}

	private func load(offset: Int) async {
		loading = true
		defer { loading = false }
		do {
			let page = try await model.api.presentations(limit: pageSize, offset: offset)
			presentations = offset == 0 ? page.presentations : presentations + page.presentations
			hasMore = page.hasMore
			failure = nil
		} catch is CancellationError {
		} catch {
			failure = error.localizedDescription
			hasMore = false
			model.handle(error)
		}
	}
}
