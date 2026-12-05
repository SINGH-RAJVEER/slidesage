import Foundation

enum AppConfig {
	/// The API origin, set per build configuration by `SLIDESAGE_API_BASE_URL`
	/// in `Config/*.xcconfig` and read from Info.plist.
	static let apiBaseURL: URL = {
		guard
			let value = Bundle.main.object(forInfoDictionaryKey: "SlideSageAPIBaseURL") as? String,
			let url = URL(string: value),
			url.scheme != nil
		else {
			return URL(string: "https://api.slidesage.app")!
		}
		return url
	}()
}
