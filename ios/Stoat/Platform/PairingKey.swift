import Foundation
import Security

/// Terminal pairing and account sync have separate, non-synchronizing Keychain
/// records. Preserve the original pairing service for existing installations.
struct DeviceCredential {
    enum Service: String {
        case pairing = "com.ruiiiovo.stoat.pairing"
        case account = "com.ruiiiovo.stoat.account.v1"
    }

    let service: Service
    var account = "primary"

    private var query: [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: service.rawValue,
         kSecAttrAccount as String: account,
         kSecAttrSynchronizable as String: false]
    }

    func readData() throws -> Data? {
        var request = query
        request[kSecReturnData as String] = true
        request[kSecMatchLimit as String] = kSecMatchLimitOne
        var item: CFTypeRef?
        let result = SecItemCopyMatching(request as CFDictionary, &item)
        if result == errSecItemNotFound { return nil }
        guard result == errSecSuccess, let data = item as? Data, !data.isEmpty else {
            throw MobileFailure.keychain
        }
        return data
    }

    func read() throws -> String? {
        guard var data = try readData() else { return nil }
        defer { data.resetBytes(in: data.startIndex ..< data.endIndex) }
        guard let secret = String(data: data, encoding: .utf8) else { throw MobileFailure.keychain }
        return secret
    }

    func save(_ secret: String) throws {
        try saveData(Data(secret.utf8))
    }

    func saveData(_ data: Data) throws {
        guard !data.isEmpty else { throw MobileFailure.keychain }
        let values: [String: Any] = [
            kSecAttrAccessible as String: kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
            kSecValueData as String: data,
        ]
        var result = SecItemUpdate(query as CFDictionary, values as CFDictionary)
        if result == errSecItemNotFound {
            result = SecItemAdd(query.merging(values) { _, new in new } as CFDictionary, nil)
        }
        guard result == errSecSuccess else { throw MobileFailure.keychain }
    }

    func clear() throws {
        let result = SecItemDelete(query as CFDictionary)
        guard result == errSecSuccess || result == errSecItemNotFound else {
            throw MobileFailure.keychain
        }
    }
}
