import Foundation
#if canImport(Security)
import Security
#endif

/// Where the JWT lives between launches. Signing out deletes it: the API's
/// sign-out route only clears a browser cookie, so it has nothing to revoke.
public protocol TokenStore: Sendable {
	func load() -> String?
	func save(_ token: String)
	func clear()
}

/// Keeps the token in memory, for previews and tests.
public final class MemoryTokenStore: TokenStore, @unchecked Sendable {
	private let lock = NSLock()
	private var token: String?

	public init(token: String? = nil) {
		self.token = token
	}

	public func load() -> String? {
		lock.withLock { token }
	}

	public func save(_ token: String) {
		lock.withLock { self.token = token }
	}

	public func clear() {
		lock.withLock { token = nil }
	}
}

#if canImport(Security)
/// Keeps the token in the Keychain, readable after the first unlock and never
/// migrated to another device.
public struct KeychainTokenStore: TokenStore {
	private let service: String
	private let account = "session-jwt"

	public init(service: String = "app.slidesage.ios") {
		self.service = service
	}

	public func load() -> String? {
		var query = baseQuery
		query[kSecReturnData as String] = true
		query[kSecMatchLimit as String] = kSecMatchLimitOne
		var result: AnyObject?
		guard SecItemCopyMatching(query as CFDictionary, &result) == errSecSuccess,
			let data = result as? Data
		else {
			return nil
		}
		return String(data: data, encoding: .utf8)
	}

	public func save(_ token: String) {
		let data = Data(token.utf8)
		let update = [kSecValueData as String: data]
		if SecItemUpdate(baseQuery as CFDictionary, update as CFDictionary) == errSecItemNotFound {
			var item = baseQuery
			item[kSecValueData as String] = data
			item[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
			SecItemAdd(item as CFDictionary, nil)
		}
	}

	public func clear() {
		SecItemDelete(baseQuery as CFDictionary)
	}

	private var baseQuery: [String: Any] {
		[
			kSecClass as String: kSecClassGenericPassword,
			kSecAttrService as String: service,
			kSecAttrAccount as String: account,
		]
	}
}
#endif
