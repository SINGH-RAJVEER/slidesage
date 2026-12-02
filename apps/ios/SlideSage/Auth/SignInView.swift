import SlideSageKit
import SwiftUI

/// Password and emailed-code sign-in. Accounts are created on the web for now.
struct SignInView: View {
	private enum Method: String, CaseIterable, Identifiable {
		case password = "Password"
		case code = "Email code"
		var id: Self { self }
	}

	@Environment(AppModel.self) private var model
	@State private var method = Method.password
	@State private var email = ""
	@State private var password = ""
	@State private var code = ""
	@State private var codeSent = false
	@State private var working = false
	@State private var message: String?

	var body: some View {
		NavigationStack {
			Form {
				Section {
					Picker("Sign in with", selection: $method) {
						ForEach(Method.allCases) { Text($0.rawValue).tag($0) }
					}
					.pickerStyle(.segmented)
					.listRowBackground(Color.clear)
				}

				Section {
					TextField("Email", text: $email)
						.textContentType(.username)
						.keyboardType(.emailAddress)
						.textInputAutocapitalization(.never)
						.autocorrectionDisabled()
					switch method {
					case .password:
						SecureField("Password", text: $password)
							.textContentType(.password)
					case .code:
						if codeSent {
							TextField("6-digit code", text: $code)
								.textContentType(.oneTimeCode)
								.keyboardType(.numberPad)
						}
					}
				} footer: {
					if let message {
						Text(message).foregroundStyle(.red)
					}
				}

				Section {
					Button(action: submit) {
						HStack {
							Text(buttonTitle)
							if working {
								Spacer()
								ProgressView()
							}
						}
					}
					.disabled(!canSubmit)
					if method == .code, codeSent {
						Button("Send a new code") { send() }
							.disabled(working)
					}
				}
			}
			.navigationTitle("SlideSage")
			.onChange(of: method) {
				message = nil
				codeSent = false
				code = ""
			}
		}
	}

	private var trimmedEmail: String {
		email.trimmingCharacters(in: .whitespacesAndNewlines)
	}

	private var buttonTitle: String {
		switch method {
		case .password: "Sign in"
		case .code: codeSent ? "Sign in" : "Email me a code"
		}
	}

	private var canSubmit: Bool {
		guard !working, trimmedEmail.contains("@") else { return false }
		switch method {
		case .password: return !password.isEmpty
		case .code: return !codeSent || code.count >= 6
		}
	}

	private func submit() {
		if method == .code, !codeSent {
			send()
			return
		}
		run {
			switch method {
			case .password: try await model.signIn(email: trimmedEmail, password: password)
			case .code: try await model.signIn(email: trimmedEmail, code: code)
			}
		}
	}

	private func send() {
		run {
			try await model.sendSignInCode(email: trimmedEmail)
			codeSent = true
			message = nil
		}
	}

	private func run(_ action: @escaping () async throws -> Void) {
		working = true
		message = nil
		Task {
			defer { working = false }
			do {
				try await action()
			} catch {
				message = error.localizedDescription
			}
		}
	}
}
