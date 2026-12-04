import SlideSageKit
import SwiftUI

/// The signed-in user's presentations, newest first, loaded a page at a time.
struct LibraryView: View {
	let user: User

	@Environment(AppModel.self) private var model
	@Environment(\.colorScheme) private var colorScheme
	@Environment(\.dynamicTypeSize) private var typeSize
	@State private var presentations: [PresentationSummary] = []
	@State private var hasMore = true
	@State private var loading = false
	@State private var failure: (message: String, offset: Int)?

	private let pageSize = 20

	var body: some View {
		NavigationStack {
			ScrollView {
				LazyVStack(alignment: .leading, spacing: 0) {
					if let latest = presentations.first {
						Text("Latest")
							.font(.headline)
							.accessibilityAddTraits(.isHeader)
							.padding(.bottom, 12)
						presentationLink(latest) { featured(latest) }
							.onAppear { loadNextPage(after: latest) }

						if presentations.count > 1 {
							Text("Recent")
								.font(.headline)
								.accessibilityAddTraits(.isHeader)
								.padding(.top, 28)
								.padding(.bottom, 4)
						}

						ForEach(presentations.dropFirst()) { presentation in
							presentationLink(presentation) { row(presentation) }
								.onAppear { loadNextPage(after: presentation) }
							Divider()
						}
					}

					if loading {
						ProgressView()
							.frame(maxWidth: .infinity)
							.padding(24)
					} else if let failure {
						ContentUnavailableView {
							Label("Couldn't load presentations", systemImage: "exclamationmark.triangle")
						} description: {
							Text(failure.message)
						} actions: {
							Button("Try again") {
								Task { await load(offset: failure.offset) }
							}
							.slideActionStyle()
						}
					} else if presentations.isEmpty, !hasMore {
						ContentUnavailableView(
							"No presentations yet",
							systemImage: "rectangle.on.rectangle",
							description: Text("Presentations you generate on slidesage.app appear here.")
						)
					}
				}
				.frame(maxWidth: 640)
				.padding(.horizontal, 22)
				.padding(.top, 16)
				.padding(.bottom, 24)
				.frame(maxWidth: .infinity)
			}
			.background { StudioBackdrop() }
			.navigationTitle("Presentations")
			.navigationBarTitleDisplayMode(.large)
			.navigationDestination(for: PresentationSummary.self) { DeckView(presentation: $0) }
			.toolbar {
				ToolbarItem(placement: .topBarTrailing) {
					Menu {
						Text(user.email)
						Text("\(user.slideTokens, format: .number.precision(.fractionLength(0...1))) points")
						Button(role: .destructive) {
							model.signOut()
						} label: {
							Label("Sign out", systemImage: "rectangle.portrait.and.arrow.right")
						}
					} label: {
						Label("Account", systemImage: "person.crop.circle")
					}
				}
			}
			.refreshable { await load(offset: 0) }
			.task {
				if presentations.isEmpty, hasMore, failure == nil {
					await load(offset: 0)
				}
			}
		}
	}

	@ViewBuilder
	private func presentationLink<Content: View>(
		_ presentation: PresentationSummary,
		@ViewBuilder content: () -> Content
	) -> some View {
		if presentation.status == .ready {
			NavigationLink(value: presentation, label: content)
				.buttonStyle(.plain)
		} else {
			content()
		}
	}

	private func featured(_ presentation: PresentationSummary) -> some View {
		let title = presentation.displayTitle
		let shape = RoundedRectangle(cornerRadius: 18)
		return VStack(alignment: .leading, spacing: 12) {
			LinearGradient(
				colors: [Color(hex: "#202d46"), Color(hex: "#344b70")],
				startPoint: .topLeading,
				endPoint: .bottomTrailing
			)
			.aspectRatio(16.0 / 9, contentMode: .fit)
			.overlay {
				GeometryReader { geometry in
					SlideStack()
						.frame(width: geometry.size.width * 0.62)
						.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .trailing)
						.offset(x: 16, y: -12)
				}
			}
			.overlay(alignment: .bottomLeading) {
				if !typeSize.isAccessibilitySize {
					Text(title)
						.font(.system(.largeTitle, design: .serif, weight: .bold))
						.foregroundStyle(.white)
						.lineLimit(3)
						.padding(18)
				}
			}
			.clipShape(shape)
			.shadow(color: .black.opacity(0.16), radius: 16, y: 8)

			if typeSize.isAccessibilitySize {
				Text(title)
					.font(.system(.title, design: .serif, weight: .bold))
			}

			HStack(alignment: .firstTextBaseline) {
				metadata(presentation)
				if presentation.status == .ready, !typeSize.isAccessibilitySize {
					Spacer(minLength: 8)
					Label("Open deck", systemImage: "arrow.up.right")
						.font(.subheadline.weight(.medium))
						.foregroundStyle(StudioPalette.tint(for: colorScheme))
						.accessibilityHidden(true)
				}
			}
		}
		.contentShape(Rectangle())
		.accessibilityElement(children: .combine)
	}

	private func row(_ presentation: PresentationSummary) -> some View {
		HStack(spacing: 14) {
			Image(systemName: "rectangle.inset.filled")
				.font(.title3)
				.foregroundStyle(StudioPalette.tint(for: colorScheme))
				.frame(width: 30)
				.accessibilityHidden(true)

			VStack(alignment: .leading, spacing: 4) {
				Text(presentation.displayTitle)
					.font(.headline)
				metadata(presentation)
			}
			Spacer(minLength: 0)
			if presentation.status == .ready {
				Image(systemName: "chevron.forward")
					.font(.footnote.weight(.semibold))
					.foregroundStyle(.secondary)
					.accessibilityHidden(true)
			}
		}
		.padding(.vertical, 12)
		.frame(minHeight: 62)
		.contentShape(Rectangle())
		.accessibilityElement(children: .combine)
	}

	private func metadata(_ presentation: PresentationSummary) -> some View {
		VStack(alignment: .leading, spacing: 4) {
			ViewThatFits(in: .horizontal) {
				HStack(spacing: 6) {
					cardCount(presentation)
					Image(systemName: "circle.fill")
						.font(.system(size: 3))
						.accessibilityHidden(true)
					Text(presentation.updatedAt, style: .relative)
				}
				VStack(alignment: .leading, spacing: 2) {
					cardCount(presentation)
					Text(presentation.updatedAt, style: .relative)
				}
			}

			switch presentation.status {
			case .generating: Label("Generating", systemImage: "hourglass")
			case .failed: Label("Failed", systemImage: "exclamationmark.circle").foregroundStyle(.red)
			default: EmptyView()
			}
		}
		.font(.subheadline)
		.foregroundStyle(.secondary)
	}

	private func cardCount(_ presentation: PresentationSummary) -> Text {
		let count = presentation.slideCount
		return count == 1 ? Text("1 card") : Text("\(count) cards")
	}

	private func loadNextPage(after presentation: PresentationSummary) {
		guard presentation.id == presentations.last?.id else { return }
		Task {
			guard hasMore, failure == nil else { return }
			await load(offset: presentations.count)
		}
	}

	private func load(offset: Int) async {
		guard !loading else { return }
		loading = true
		defer { loading = false }
		do {
			let page = try await model.api.presentations(limit: pageSize, offset: offset)
			presentations = offset == 0 ? page.presentations : presentations + page.presentations
			hasMore = page.hasMore
			failure = nil
		} catch is CancellationError {
		} catch {
			failure = (error.localizedDescription, offset)
			model.handle(error)
		}
	}
}

extension PresentationSummary {
	var displayTitle: String {
		let title = title.trimmingCharacters(in: .whitespacesAndNewlines)
		return title.isEmpty ? prompt : title
	}
}
