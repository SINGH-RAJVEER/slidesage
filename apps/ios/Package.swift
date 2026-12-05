// swift-tools-version: 6.0
// The app as a SwiftPM package, for building with xtool on Linux. Xcode builds
// use project.json instead; both compile the same sources in SlideSage/.
import PackageDescription

let package = Package(
	name: "SlideSage",
	platforms: [
		.iOS(.v17),
		.macOS(.v14),
	],
	products: [
		.library(name: "SlideSage", targets: ["SlideSage"]),
	],
	dependencies: [
		.package(path: "SlideSageKit"),
	],
	targets: [
		.target(
			name: "SlideSage",
			dependencies: [
				.product(name: "SlideSageKit", package: "SlideSageKit"),
			],
			path: "SlideSage"
		),
	],
	swiftLanguageModes: [.v5]
)
