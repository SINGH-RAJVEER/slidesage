import SlideSageKit
import SwiftUI

struct GenerateView: View {
	let onSubmitted: () -> Void

	@Environment(\.dismiss) private var dismiss
	@Environment(AppModel.self) private var model
	@FocusState private var topicFocused: Bool
	@State private var topic = ""
	@State private var count = 8
	@State private var jobID = UUID()
	@State private var receipt: GenerationReceipt?
	@State private var status: GenerationStatus?
	@State private var submitting = false
	@State private var failure: String?
	@State private var statusFailure: String?
	@State private var statusRetry = 0

	var body: some View {
		NavigationStack {
			ScrollView {
				VStack(alignment: .leading, spacing: 20) {
					if receipt == nil {
						composer
					} else {
						progress
							.task(id: statusRetry) { await watchStatus() }
					}
				}
				.frame(maxWidth: 460)
				.padding(24)
				.frame(maxWidth: .infinity)
			}
			.scrollDismissesKeyboard(.interactively)
			.background { StudioBackdrop() }
			.navigationTitle("New presentation")
			.navigationBarTitleDisplayMode(.inline)
			.toolbar {
				ToolbarItem(placement: .cancellationAction) {
					Button(receipt == nil ? "Cancel" : "Done") { dismiss() }
						.disabled(submitting)
				}
			}
		}
		.interactiveDismissDisabled(submitting)
	}

	private var composer: some View {
		VStack(alignment: .leading, spacing: 16) {
			Text("Topic")
				.font(.headline)
			TextField("What should the presentation cover?", text: $topic, axis: .vertical)
				.lineLimit(3...6)
				.focused($topicFocused)
				.disabled(submitting)

			if trimmedTopic.utf8.count > 400 {
				Text("Shorten the topic to fit the 400-byte limit.")
					.font(.subheadline)
					.foregroundStyle(.red)
			}

			Divider()
			Stepper("\(count) cards", value: $count, in: 5...40)
				.disabled(submitting)
			Divider()
			Text("Generation uses points from your SlideSage balance.")
				.font(.footnote)
				.foregroundStyle(.secondary)

			if let failure {
				Text(failure)
					.font(.subheadline)
					.foregroundStyle(.red)
			}

			Button(action: submit) {
				Group {
					if submitting {
						ProgressView()
							.accessibilityLabel("Submitting presentation")
					} else {
						Label("Generate", systemImage: "sparkles")
					}
				}
				.frame(maxWidth: .infinity, minHeight: 36)
			}
			.slideActionStyle(prominent: true)
			.disabled(submitting || trimmedTopic.isEmpty || trimmedTopic.utf8.count > 400)
		}
		.onChange(of: trimmedTopic) { resetSubmission() }
		.onChange(of: count) { resetSubmission() }
	}

	private var progress: some View {
		VStack(alignment: .leading, spacing: 16) {
			Text(trimmedTopic)
				.font(.system(.largeTitle, design: .serif, weight: .bold))
				.accessibilityAddTraits(.isHeader)

			switch status?.status {
			case "succeeded":
				Label("Presentation ready", systemImage: "checkmark.circle")
			case "failed", "cancelled":
				Label(status?.error ?? "Generation ended before the presentation was ready.", systemImage: "exclamationmark.circle")
			default:
				if let statusFailure {
					Text(statusFailure).foregroundStyle(.secondary)
					Button("Check again") { statusRetry += 1 }
						.slideActionStyle()
				} else if let progress = status?.progress, progress.total > 0 {
					ProgressView(value: Double(min(max(0, progress.completed), progress.total)), total: Double(progress.total)) {
						Text("Generating presentation")
					}
				} else {
					ProgressView(status?.status == "running" ? "Generating presentation" : "Presentation queued")
				}
				Text("You can close this sheet while generation continues.")
					.font(.footnote)
					.foregroundStyle(.secondary)
			}
		}
	}

	private var trimmedTopic: String {
		topic.trimmingCharacters(in: .whitespacesAndNewlines)
	}

	private func resetSubmission() {
		jobID = UUID()
		failure = nil
	}

	private func submit() {
		guard !submitting, !trimmedTopic.isEmpty, trimmedTopic.utf8.count <= 400 else { return }
		let submittedTopic = trimmedTopic
		let submittedCount = count
		let submittedID = jobID
		submitting = true
		topicFocused = false
		failure = nil
		Task {
			defer { submitting = false }
			do {
				receipt = try await model.api.generatePresentation(topic: submittedTopic, slideCount: submittedCount, jobID: submittedID)
				onSubmitted()
			} catch {
				failure = error.localizedDescription
				model.handle(error)
			}
		}
	}

	private func watchStatus() async {
		guard let receipt else { return }
		statusFailure = nil
		do {
			while !Task.isCancelled {
				let update = try await model.api.generationStatus(jobID: receipt.jobID)
				try Task.checkCancellation()
				status = update
				switch update.status {
				case "queued", "running", "retrying": try await Task.sleep(for: .seconds(4))
				default: return
				}
			}
		} catch is CancellationError {
		} catch {
			guard !Task.isCancelled else { return }
			statusFailure = error.localizedDescription
			model.handle(error)
		}
	}
}
