import AuthenticationServices
import UIKit

/// Shows a page of the server's, or of Google's or Microsoft's, in Safari's
/// own sheet: where the person is signed in to what they are signed in to in
/// Safari, and where Envelope sees nothing of what they type.
@MainActor
final class Browser: NSObject, ASWebAuthenticationPresentationContextProviding {
  private var session: ASWebAuthenticationSession?
  private weak var window: UIWindow?

  func visit(_ url: URL, back: String, over window: UIWindow?) async throws -> URL {
    leave()
    self.window = window
    let scheme = URL(string: back)?.scheme ?? back
    defer { session = nil }
    return try await withCheckedThrowingContinuation { done in
      let session = ASWebAuthenticationSession(url: url, callback: .customScheme(scheme)) {
        address, error in
        if let address {
          done.resume(returning: address)
        } else if let error, (error as? ASWebAuthenticationSessionError)?.code != .canceledLogin {
          done.resume(throwing: error)
        } else {
          done.resume(throwing: CancellationError())
        }
      }
      session.presentationContextProvider = self
      self.session = session
      session.start()
    }
  }

  func leave() {
    session?.cancel()
    session = nil
  }

  func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
    window ?? ASPresentationAnchor()
  }
}
