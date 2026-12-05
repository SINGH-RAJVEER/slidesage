# iOS app

- `apps/ios` holds a native SwiftUI app for iPhone and iPad. Sign in to generate presentations, browse your library, and page through a deck.
- It talks to the same API as the web app, with the JWT sent as `Authorization: Bearer` rather than a cookie.

## Layout

| Path | Contents |
| --- | --- |
| `apps/ios/project.json` | XcodeGen spec. The `.xcodeproj` is generated from it and not committed |
| `apps/ios/Package.swift`, `apps/ios/xtool.yml` | The same app as a SwiftPM package, for building on Linux with xtool |
| `apps/ios/Config/*.xcconfig` | Per-configuration API origin and optional local overrides |
| `apps/ios/SlideSage` | The app target: session state, sign-in, library, and the card renderer |
| `apps/ios/SlideSageKit` | A Swift package with no UI: card document models, API client, themes, and token storage |

- `SlideSageKit` uses Foundation only, apart from the Keychain store, so its tests also run on Linux with a Swift toolchain.
- The spec is JSON rather than YAML so it can keep tab indentation. XcodeGen picks its parser from the file extension.

## Setup on a Mac

1. On a Mac with Xcode 26 or later, install XcodeGen: `brew install xcodegen`.
2. From `apps/ios`, run `xcodegen generate --spec project.json`. Re-run it after adding, moving, or removing files.
3. Open `SlideSage.xcodeproj` and run the `SlideSage` scheme.

- Debug builds use `http://localhost:8000`, which reaches `just api` from the simulator. On a device, override `SLIDESAGE_API_BASE_URL` with your machine's LAN address.
- Release builds use `https://api.slidesage.app`.
- Put per-developer values in `apps/ios/Config/Local.xcconfig`, which git ignores:

```xcconfig
SLIDESAGE_DEVELOPMENT_TEAM = ABCDE12345
SLIDESAGE_API_BASE_URL = http:/$()/192.168.1.20:8000
```

- `$()` keeps xcconfig from reading `//` as a comment.
- Info.plist allows plain HTTP only to local network addresses (`NSAllowsLocalNetworking`).

## Setup on Linux with xtool

[xtool](https://xtool.sh) builds the app on Linux and installs it on a USB-connected iPhone. It is a third-party tool that uses Apple's private sign-in APIs, and Apple licenses the iOS SDK for Apple hardware only.

1. Download an Xcode 26 or later `.xip` from <https://developer.apple.com/download/all/?q=Xcode> while signed in with your Apple ID.
2. Install the iOS SDK from it: `nix shell nixpkgs#xtool -c xtool sdk install ~/Downloads/Xcode_<version>.xip`. Check with `xtool sdk status`.
3. Sign in with your Apple ID in your own terminal: `nix shell nixpkgs#xtool -c xtool auth login --mode password`. It asks for your password and a two-factor code. A free Apple ID works.
4. Turn on Developer Mode on the iPhone, connect it by USB, and tap Trust. NixOS needs `services.usbmuxd.enable = true`.
5. From `apps/ios`, run `nix shell nixpkgs#xtool -c xtool dev`. The first build compiles the SDK modules and takes several minutes.
6. On first launch, trust your Apple ID under Settings, General, VPN & Device Management.

- xtool reads the extra Info.plist keys from `Config/xtool-Info.plist`. It points at production, because a phone cannot reach `localhost`. To use a local API, change `SlideSageAPIBaseURL` to this machine's LAN address.
- With a free Apple ID, xtool prefixes the bundle ID and the install expires after 7 days. Run `xtool dev` again to reinstall.
- Build output goes to `apps/ios/xtool/`, which git ignores.

## Tests

- In Xcode, the `SlideSage` scheme's test action runs the `SlideSageKit` tests.
- From `apps/ios/SlideSageKit`, `swift test` runs them on macOS or Linux.
- On Linux without Swift installed: `nix shell nixpkgs#swift nixpkgs#swiftpm nixpkgs#binutils nixpkgs#clang -c swift test`. SwiftPM needs `ar` and `clang` on PATH, which the Swift package alone does not provide.
- Fixtures:
	- `Fixtures/templates.json` holds the six curated template documents, taken from `apps/api/internal/cards/data/templates.json`.
	- `Fixtures/widgets.json` covers charts, meters, tables, callouts, and layout and node types the app does not know.
- `Sources/SlideSageKit/Resources/themes.json` is a copy of `apps/api/internal/cards/data/themes.json`. A test fails when they differ, so copy the file again after changing a theme in `libs/cards`.
- CI does not run these tests yet, so the drift check only catches a stale copy when someone runs `swift test`.

## Appearance and navigation

- Build with the iOS 26 SDK or newer. The app uses native Liquid Glass for the navigation toolbar, sign-in action, and deck controls on iOS and iPadOS 26 and later. On versions 17 through 18 it uses standard buttons and materials.
- On iPhone, the native bottom tab bar switches between Presentations and Account. Tap the plus button in either page's toolbar to create a presentation.
- The library puts the latest presentation first with a generated title cover, then lists recent decks. Pull down to refresh or use the retry button if a request fails.
- Swipe or use the arrows in the reader to move between cards. A speaker-notes button appears when the current card has notes. The reader background picks up the deck theme.

## Sessions

- Password and emailed-code sign-in use the same routes as the web app. Every sign-in response carries `token`, which the app keeps in the Keychain, readable after first unlock and never synced to another device.
- On launch, `/auth/get-session` checks the stored token. That route answers `null` with status 200 for a bad token, and the app clears the token and shows sign-in.
- A network failure at launch shows sign-in but keeps the token, so the next launch can try again.
- Signing out deletes the Keychain item. The API's sign-out route only clears a browser cookie, so the app does not call it.
- Any `401` from a later request signs the user out.

## Creating a presentation

- Enter a topic and choose 5 to 40 cards. Generate submits a job to the same API the web app uses and displays progress while the sheet is open. Retrying the same draft in the sheet reuses its submission ID.
- Closing the sheet after submission returns to a refreshed library. The server continues generating in the background. Pull down to refresh for the latest status.

## Card rendering

- The app reads `GET /presentations/{id}/document` and draws each card on a 960 by 540 canvas, scaled to fit. Every card therefore keeps 16:9, as on the web.
- Schema versions 1 to 3 decode with the same types, because versions 2 and 3 only added node types and layouts. A higher version fails to decode with an error instead of rendering partly.
- An unknown layout falls back to a plain vertical stack. Unknown node types are skipped.
- Theme colors come from `themes.json`. Theme fonts are not bundled yet: serif faces use the system serif design, IBM Plex Mono uses the system monospaced design, and the rest use the default sans-serif.
- Charts use Swift Charts with the theme's series colors and read their values to VoiceOver as text.
- Images load through `/presentations/{id}/assets/{sha256}` with the bearer token. Hotlinked stock photos load from the `url` on their asset instead. Images are cached by digest for the life of the process.
- Speaker notes open in a sheet from the deck view.

## Not yet built

| Feature | Why it waits |
| --- | --- |
| Outline editing and research options | The mobile composer submits a topic and card count. Use the web app to review and edit an outline or configure research. |
| Editing and AI revisions | Needs the document editing model from `libs/cards/src/edit.ts` ported or served by the API |
| Account creation and password reset | Use the web app for now |
| Google and GitHub sign-in | Needs `ASWebAuthenticationSession`, a callback scheme the API can redirect to, and a token handoff. App Store rules then also require Sign in with Apple |
| Passkeys | The relying party ID is `slidesage.app`. Needs the associated-domains entitlement and an `apple-app-site-association` file served from `slidesage.app` |
| Buying points and ad rewards | Razorpay checkout for digital credit breaks App Store guideline 3.1.1. Points would need In-App Purchase with server-side receipt verification |
| Sharing and PPTX export | Straightforward follow-ups on the existing share and export routes |
| Theme fonts | Bundle DM Sans, Fraunces, Space Grotesk, and IBM Plex Mono and register them in Info.plist |
| Photo credits | `Asset.source` carries the photographer and provider. Unsplash requires that credit wherever a photo is shown, so add it before shipping |
