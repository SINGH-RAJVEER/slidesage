import SlideSageKit
import SwiftUI

@main
struct SlideSageApp: App {
	@State private var model = AppModel(baseURL: AppConfig.apiBaseURL, tokens: KeychainTokenStore())

	var body: some Scene {
		WindowGroup {
			RootView()
				.environment(model)
				.task { await model.restoreSession() }
		}
	}
}

struct RootView: View {
	@Environment(AppModel.self) private var model
	@Environment(\.colorScheme) private var colorScheme

	var body: some View {
		Group {
			switch model.state {
			case .restoring:
				ProgressView()
					.frame(maxWidth: .infinity, maxHeight: .infinity)
					.background { StudioBackdrop() }
			case .signedOut:
				SignInView()
			case .signedIn(let user):
				WorkspaceView(user: user)
			}
		}
		.tint(StudioPalette.tint(for: colorScheme))
	}
}
