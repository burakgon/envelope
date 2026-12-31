import Foundation
import Security

/// What Envelope leaves for its part that shows notifications. It lies in the
/// keychain of this device, where only these two find it, and can be read once
/// the device was unlocked after a start.
public enum Kept: String, Sendable {
  case keys, words

  struct Failed: Error { let status: OSStatus }

  /// The name that both have for it, which begins with whose app it is.
  private static let group =
    Bundle.main.object(forInfoDictionaryKey: "EnvelopeNotices") as? String ?? ""

  private var place: [CFString: Any] {
    [
      kSecClass: kSecClassGenericPassword,
      kSecAttrService: "io.github.burakgon.Envelope.notices",
      kSecAttrAccount: rawValue,
      kSecAttrAccessGroup: Self.group,
    ]
  }

  public func read<T: Decodable>(_ type: T.Type = T.self) -> T? {
    var found: CFTypeRef?
    let asks = place.merging([kSecReturnData: true]) { $1 }
    guard SecItemCopyMatching(asks as CFDictionary, &found) == errSecSuccess,
      let data = found as? Data
    else { return nil }
    return try? JSONDecoder().decode(type, from: data)
  }

  public func write(_ value: some Encodable) throws {
    let with: [CFString: Any] = [
      kSecValueData: try JSONEncoder().encode(value),
      kSecAttrAccessible: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
    ]
    var status = SecItemUpdate(place as CFDictionary, with as CFDictionary)
    if status == errSecItemNotFound {
      status = SecItemAdd(place.merging(with) { $1 } as CFDictionary, nil)
    }
    if status != errSecSuccess { throw Failed(status: status) }
  }

  public func forget() {
    SecItemDelete(place as CFDictionary)
  }
}
