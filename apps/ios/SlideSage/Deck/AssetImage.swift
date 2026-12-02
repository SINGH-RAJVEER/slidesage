import SlideSageKit
import SwiftUI
import UIKit

/// Resolves a card's image asset: hotlinked photos load from their own URL,
/// stored images through the authenticated asset route. Assets are content
/// addressed, so loaded images are cached by digest for the app's lifetime.
struct AssetSource {
	let api: APIClient
	let presentationID: String
	let assets: [String: Asset]

	@MainActor private static let cache = NSCache<NSString, UIImage>()

	@MainActor
	func image(for assetID: String) async -> UIImage? {
		if let cached = Self.cache.object(forKey: assetID as NSString) {
			return cached
		}
		let data: Data?
		if let url = assets[assetID]?.url {
			data = try? await URLSession.shared.data(from: url).0
		} else {
			data = try? await api.assetData(presentationID: presentationID, assetID: assetID)
		}
		guard let data, let image = UIImage(data: data) else { return nil }
		Self.cache.setObject(image, forKey: assetID as NSString)
		return image
	}
}

/// One image node, cropped around its focus or letterboxed.
struct AssetImage: View {
	let node: ImageNode
	let assets: AssetSource
	let style: CardStyle

	@State private var image: UIImage?

	var body: some View {
		GeometryReader { proxy in
			ZStack {
				style.rule
				if let image {
					switch node.fit {
					case .cover:
						Image(uiImage: image)
							.resizable()
							.scaledToFill()
							.frame(width: proxy.size.width, height: proxy.size.height, alignment: alignment)
					case .contain:
						Image(uiImage: image)
							.resizable()
							.scaledToFit()
					}
				}
			}
			.frame(width: proxy.size.width, height: proxy.size.height)
			.clipped()
		}
		.accessibilityElement()
		.accessibilityLabel(node.alt)
		.accessibilityAddTraits(.isImage)
		.task(id: node.assetId) {
			image = await assets.image(for: node.assetId)
		}
	}

	/// Approximates the crop focus with the nearest of nine alignments.
	private var alignment: Alignment {
		let focus = node.focus ?? FocusPoint(x: 0.5, y: 0.5)
		let horizontal: HorizontalAlignment = focus.x < 0.34 ? .leading : focus.x > 0.66 ? .trailing : .center
		let vertical: VerticalAlignment = focus.y < 0.34 ? .top : focus.y > 0.66 ? .bottom : .center
		return Alignment(horizontal: horizontal, vertical: vertical)
	}
}
