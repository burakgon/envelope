import CryptoKit
import Foundation

/// What a server seals notifications for this device with (RFC 8291), so that
/// nobody who carries them can read them.
public struct Keys: Codable, Sendable {
  struct NotOurs: Error {}

  private let key: Data
  private let secret: Data

  public init() {
    key = P256.KeyAgreement.PrivateKey().rawRepresentation
    secret = SymmetricKey(size: .bits128).withUnsafeBytes { Data($0) }
  }

  init(key: Data, secret: Data) {
    (self.key, self.secret) = (key, secret)
  }

  /// The half of the key that the server gets, and the secret, as browsers
  /// write them.
  public func said() throws -> (p256dh: String, auth: String) {
    let mine = try P256.KeyAgreement.PrivateKey(rawRepresentation: key)
    return (mine.publicKey.x963Representation.base64url, secret.base64url)
  }

  /// Opens a message. It begins with a salt, the length of a part and the key
  /// of who sealed it (RFC 8188), and what follows is the only part.
  public func open(_ sealed: Data) throws -> Data {
    let sealed = Data(sealed)
    guard sealed.count > 86 + 16, sealed[20] == 65 else { throw NotOurs() }
    let (salt, rest) = (sealed[..<16], sealed[86...])
    let mine = try P256.KeyAgreement.PrivateKey(rawRepresentation: key)
    let theirs = try P256.KeyAgreement.PublicKey(x963Representation: sealed[21..<86])
    let info =
      Data("WebPush: info\0".utf8) + mine.publicKey.x963Representation
      + theirs.x963Representation
    let shared = try mine.sharedSecretFromKeyAgreement(with: theirs)
      .hkdfDerivedSymmetricKey(
        using: SHA256.self, salt: secret, sharedInfo: info, outputByteCount: 32)
    func derived(_ what: String, _ length: Int) -> SymmetricKey {
      HKDF<SHA256>.deriveKey(
        inputKeyMaterial: shared, salt: salt,
        info: Data("Content-Encoding: \(what)\0".utf8), outputByteCount: length)
    }
    let nonce = try AES.GCM.Nonce(data: derived("nonce", 12).withUnsafeBytes { Data($0) })
    let box = try AES.GCM.SealedBox(
      nonce: nonce, ciphertext: rest.dropLast(16), tag: rest.suffix(16))
    let opened = try AES.GCM.open(box, using: derived("aes128gcm", 16))
    // A 2 says that it ends there. Noughts may follow, to hide how long it is.
    guard let end = opened.lastIndex(where: { $0 != 0 }), opened[end] == 2 else {
      throw NotOurs()
    }
    return Data(opened[..<end])
  }
}

extension Data {
  var base64url: String {
    base64EncodedString()
      .replacing("+", with: "-").replacing("/", with: "_").replacing("=", with: "")
  }

  public init?(base64url text: String) {
    let plain = text.replacing("-", with: "+").replacing("_", with: "/")
    self.init(base64Encoded: plain + String(repeating: "=", count: (4 - plain.count % 4) % 4))
  }
}
