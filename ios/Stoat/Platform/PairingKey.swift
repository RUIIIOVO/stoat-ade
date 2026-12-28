import Foundation
import Security

struct PairingKey {
    var account = "primary"
    private var query: [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: "com.ruiiiovo.stoat.pairing",
         kSecAttrAccount as String: account,
         kSecAttrSynchronizable as String: false]
    }

    func read() throws -> String? {
        var request = query
        request[kSecReturnData as String] = true
        request[kSecMatchLimit as String] = kSecMatchLimitOne
        var item: CFTypeRef?
        let result = SecItemCopyMatching(request as CFDictionary, &item)
        if result == errSecItemNotFound {
            return nil
        }
        guard result == errSecSuccess, let data = item as? Data,
              let secret = String(data: data, encoding: .utf8), !secret.isEmpty
        else {
            throw MobileFailure.keychain
        }
        return secret
    }

    func save(_ secret: String) throws {
        guard !secret.isEmpty else { throw MobileFailure.keychain }
        let values: [String: Any] = [
            kSecAttrAccessible as String: kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
            kSecValueData as String: Data(secret.utf8),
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
