import SlideSageKit
import SwiftUI

struct WorkspaceView: View {
	private enum Page: Hashable {
		case presentations, account
	}

	let user: User

	@State private var page = Page.presentations
	@State private var showingGenerator = false
	@State private var submittedPresentation = false
	@State private var libraryRevision = 0

	var body: some View {
		TabView(selection: $page) {
			LibraryView(onGenerate: openGenerator)
				.id(libraryRevision)
				.tabItem { Label("Presentations", systemImage: "rectangle.on.rectangle") }
				.tag(Page.presentations)

			AccountView(user: user, onGenerate: openGenerator)
				.tabItem { Label("Account", systemImage: "person.crop.circle") }
				.tag(Page.account)
		}
		.sheet(isPresented: $showingGenerator, onDismiss: finishGeneration) {
			GenerateView { submittedPresentation = true }
		}
	}

	private func openGenerator() {
		showingGenerator = true
	}

	private func finishGeneration() {
		guard submittedPresentation else { return }
		submittedPresentation = false
		libraryRevision += 1
		page = .presentations
	}
}

struct GenerateButton: View {
	let action: () -> Void

	var body: some View {
		Button(action: action) {
			Label("New presentation", systemImage: "plus")
				.labelStyle(.iconOnly)
		}
	}
}

private struct AccountView: View {
	let user: User
	let onGenerate: () -> Void

	@Environment(AppModel.self) private var model
	@State private var balance: Double?
	@State private var balanceFailure: String?
	@State private var confirmingSignOut = false

	var body: some View {
		NavigationStack {
			ScrollView {
				VStack(alignment: .leading, spacing: 12) {
					if !user.name.isEmpty {
						Text(user.name)
							.font(.title2.bold())
							.accessibilityAddTraits(.isHeader)
					}
					Text(user.email)
						.foregroundStyle(.secondary)
						.textSelection(.enabled)

					Divider().padding(.vertical, 8)

					if let balance {
						Label("\(balance, format: .number.precision(.fractionLength(0...1))) points", systemImage: "circle.hexagongrid")
					} else if let balanceFailure {
						Text(balanceFailure).foregroundStyle(.secondary)
						Button("Try again") { Task { await loadBalance() } }
					} else {
						ProgressView("Loading points")
					}

					Divider().padding(.vertical, 8)

					Button("Sign out", role: .destructive) { confirmingSignOut = true }
				}
				.frame(maxWidth: 640, alignment: .leading)
				.padding(24)
				.frame(maxWidth: .infinity)
			}
			.background { StudioBackdrop() }
			.navigationTitle("Account")
			.toolbar {
				ToolbarItem(placement: .topBarTrailing) {
					GenerateButton(action: onGenerate)
				}
			}
			.confirmationDialog("Sign out of SlideSage?", isPresented: $confirmingSignOut, titleVisibility: .visible) {
				Button("Sign out", role: .destructive) { model.signOut() }
			}
			.refreshable { await loadBalance() }
			.task { await loadBalance() }
		}
	}

	private func loadBalance() async {
		balanceFailure = nil
		do {
			let session = try await model.api.currentSession()
			try Task.checkCancellation()
			guard let session else {
				model.signOut()
				return
			}
			balance = session.user.slideTokens
		} catch is CancellationError {
		} catch {
			guard !Task.isCancelled else { return }
			balanceFailure = error.localizedDescription
			model.handle(error)
		}
	}
}
