import Foundation
import UserNotifications

/// A notification that the device shows.
public struct Shown: Equatable, Sendable {
  let id: String
  let about: String?
  /// When the server told of it, or else when it came (unix ms).
  let at: Double

  static let at = "at"

  init(id: String, about: String?, at: Double) {
    (self.id, self.about, self.at) = (id, about, at)
  }

  public init(_ there: UNNotification) {
    let (request, info) = (there.request, there.request.content.userInfo)
    self.init(
      id: request.identifier, about: info["about"] as? String,
      at: info[Self.at] as? Double ?? there.date.timeIntervalSince1970 * 1000)
  }
}

extension Told {
  /// Whether nobody needs that one any more: it was read on another device,
  /// or is done.
  public func isGone(_ about: String?) -> Bool {
    about.flatMap { gone?.contains($0) } ?? false
  }

  /// By what iOS knows those that nobody needs any more. What came later than
  /// this was said stays, and what is about the same as this takes the place
  /// of the one before by itself.
  public func old(among all: [Shown], besides about: String? = nil) -> [String] {
    guard let at else { return [] }
    return all.filter { isGone($0.about) && $0.about != about && $0.at <= at }.map(\.id)
  }

  /// Takes them back, and sets the number on the icon: this one shows nothing.
  public func takeBack() async {
    let center = UNUserNotificationCenter.current()
    let old = old(among: await center.deliveredNotifications().map(Shown.init))
    if !old.isEmpty { center.removeDeliveredNotifications(withIdentifiers: old) }
    if let unread { try? await center.setBadgeCount(unread) }
  }
}
