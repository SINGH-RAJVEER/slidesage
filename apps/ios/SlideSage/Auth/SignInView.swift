import SlideSageKit
import SwiftUI

/// Password and emailed-code sign-in. Accounts are created on the web for now.
struct SignInView: View {
	private enum Method: String, CaseIterable, Identifiable {
		case password = "Password"
		case code = "Email code"
		var id: Self { self }
	}

	private enum Field: Hashable {
		case email, password, code
	}

	@Environment(AppModel.self) private var model
	@FocusState private var focusedField: Field?
	@State private var method = Method.password
	@State private var email = ""
	@State private var password = ""
	@State private var code = ""
	@State private var codeRecipient: String?
	@State private var working = false
	@State private var message: String?

	var body: some View {
		ScrollView {
			VStack(alignment: .leading, spacing: 24) {
				header

				VStack(alignment: .leading, spacing: 14) {
					Picker("Sign in with", selection: $method) {
						ForEach(Method.allCases) { method in
							Text(method.rawValue).tag(method)
						}
					}
					.pickerStyle(.segmented)
					.disabled(working)

					fields

					if let message {
						Label(message, systemImage: "exclamationmark.circle")
							.font(.subheadline)
							.foregroundStyle(.red)
					} else if let codeRecipient, codeSent {
						Text("Code sent to \(codeRecipient).")
							.font(.subheadline)
							.foregroundStyle(.secondary)
					}

					Button(action: submit) {
						Text(buttonTitle)
							.frame(maxWidth: .infinity, minHeight: 36)
							.opacity(working ? 0 : 1)
							.overlay {
								if working {
									ProgressView()
										.accessibilityHidden(true)
								}
							}
					}
					.accessibilityLabel(buttonTitle)
					.slideActionStyle(prominent: true)
					.disabled(!canSubmit)

					if codeSent {
						Button("Send a new code", action: send)
							.frame(maxWidth: .infinity)
							.disabled(working)
					}
				}
			}
			.frame(maxWidth: 420)
			.padding(.horizontal, 24)
			.padding(.vertical, 28)
			.frame(maxWidth: .infinity)
		}
		.scrollDismissesKeyboard(.interactively)
		.background { StudioBackdrop() }
		.onChange(of: method) {
			clearCode()
		}
		.onChange(of: trimmedEmail) {
			clearCode()
		}
		.onChange(of: codeSent) { _, sent in
			if sent { focusedField = .code }
		}
	}

	private var header: some View {
		VStack(alignment: .leading, spacing: 10) {
			SlideStack()
				.frame(width: 138, height: 138)
				.frame(maxWidth: .infinity)
			Text("SlideSage")
				.font(.system(.largeTitle, design: .serif, weight: .bold))
				.accessibilityAddTraits(.isHeader)
			Text("Sign in to view your presentations.")
				.font(.body)
				.foregroundStyle(.secondary)
		}
	}

	private var fields: some View {
		VStack(spacing: 0) {
			TextField("Email", text: $email)
				.textContentType(.username)
				.keyboardType(.emailAddress)
				.textInputAutocapitalization(.never)
				.autocorrectionDisabled()
				.focused($focusedField, equals: .email)
				.submitLabel(method == .password || codeSent ? .next : .go)
				.onSubmit {
					if method == .password {
						focusedField = .password
					} else if codeSent {
						focusedField = .code
					} else {
						submit()
					}
				}
				.padding(.vertical, 13)
			Divider()

			if method == .password {
				SecureField("Password", text: $password)
					.textContentType(.password)
					.focused($focusedField, equals: .password)
					.submitLabel(.go)
					.onSubmit(submit)
					.padding(.vertical, 13)
				Divider()
			} else if codeSent {
				TextField("6-digit code", text: $code)
					.textContentType(.oneTimeCode)
					.keyboardType(.numberPad)
					.focused($focusedField, equals: .code)
					.padding(.vertical, 13)
				Divider()
			}
		}
		.disabled(working)
	}

	private var trimmedEmail: String {
		email.trimmingCharacters(in: .whitespacesAndNewlines)
	}

	private var codeSent: Bool {
		method == .code && codeRecipient == trimmedEmail
	}

	private var buttonTitle: String {
		method == .code && !codeSent ? "Email me a code" : "Sign in"
	}

	private var canSubmit: Bool {
		guard !working, trimmedEmail.contains("@") else { return false }
		switch method {
		case .password: return !password.isEmpty
		case .code: return !codeSent || code.count >= 6
		}
	}

	private func clearCode() {
		codeRecipient = nil
		code = ""
		message = nil
	}

	private func submit() {
		guard canSubmit else { return }
		if method == .code, !codeSent {
			send()
			return
		}

		let email = trimmedEmail
		let credential = method == .password ? password : code
		let method = method
		focusedField = nil
		run {
			switch method {
			case .password: try await model.signIn(email: email, password: credential)
			case .code: try await model.signIn(email: email, code: credential)
			}
		}
	}

	private func send() {
		guard !working else { return }
		let email = trimmedEmail
		run {
			try await model.sendSignInCode(email: email)
			codeRecipient = email
			code = ""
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
