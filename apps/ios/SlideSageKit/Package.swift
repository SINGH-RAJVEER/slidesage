// swift-tools-version: 5.10
import PackageDescription

let package = Package(
	name: "SlideSageKit",
	platforms: [
		.iOS(.v17),
		.macOS(.v14),
	],
	products: [
		.library(name: "SlideSageKit", targets: ["SlideSageKit"]),
	],
	targets: [
		.target(
			name: "SlideSageKit",
			resources: [.copy("Resources/themes.json")]
		),
		.testTarget(
			name: "SlideSageKitTests",
			dependencies: ["SlideSageKit"],
			resources: [.copy("Fixtures")]
		),
	]
)
