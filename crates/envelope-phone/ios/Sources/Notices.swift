import Told
import UserNotifications

struct Note: Decodable, Sendable {
  struct Button: Decodable, Sendable {
    let action: String
    let text: String
  }

  let title: String
  let line: String?
  let text: String
  let sound: Bool
  let about: String
  let sort: String
  let buttons: [Button]
}

/// Notifications, and the number on the icon.
final class Notices: NSObject, UNUserNotificationCenterDelegate, Sendable {
  private let ear: Ear

  init(ear: Ear) {
    self.ear = ear
    super.init()
    UNUserNotificationCenter.current().delegate = self
  }

  /// Whether Envelope may show them, or iOS would still ask the person.
  func may() async -> String {
    switch await UNUserNotificationCenter.current().notificationSettings().authorizationStatus {
    case .notDetermined: "unasked"
    case .denied: "no"
    default: "yes"
    }
  }

  /// Asks the person, if nobody did before, and says whether Envelope may.
  func ask() async -> Bool {
    let may = await may()
    guard may == "unasked" else { return may == "yes" }
    let center = UNUserNotificationCenter.current()
    return (try? await center.requestAuthorization(options: [.alert, .sound, .badge])) ?? false
  }

  /// What there is to see at the moment, by what each is about.
  func shown() async -> [String] {
    await UNUserNotificationCenter.current().deliveredNotifications().map(\.request.about)
  }

  func show(_ note: Note) async throws {
    let center = UNUserNotificationCenter.current()
    let content = UNMutableNotificationContent()
    content.title = note.title
    if let line = note.line { content.subtitle = line }
    content.body = note.text
    if note.sound { content.sound = .default }
    content.userInfo = ["about": note.about]
    content.threadIdentifier = note.sort
    if !note.buttons.isEmpty {
      await put(note.buttons, of: note.sort)
      content.categoryIdentifier = note.sort
    }
    try await center.add(
      UNNotificationRequest(identifier: note.about, content: content, trigger: nil))
  }

  /// iOS has to know the buttons before a notification comes with them.
  private func put(_ buttons: [Note.Button], of sort: String) async {
    let center = UNUserNotificationCenter.current()
    let category = UNNotificationCategory(
      identifier: sort,
      actions: buttons.map { UNNotificationAction(identifier: $0.action, title: $0.text) },
      intentIdentifiers: [])
    var all = await center.notificationCategories()
    if all.contains(category) { return }
    all = all.filter { $0.identifier != sort }
    all.insert(category)
    center.setNotificationCategories(all)
  }

  /// The buttons of those that the server sends.
  func name(_ words: Words) async {
    await put(
      [
        .init(action: "archive", text: words.say("notify.archive", "Archive")),
        .init(action: "read", text: words.say("notify.markRead", "Mark as Read")),
      ], of: "mail")
    await put(
      [.init(action: "complete", text: words.say("task.complete", "Mark as Done"))], of: "tasks")
  }

  func take(back about: [String]) async {
    let center = UNUserNotificationCenter.current()
    let there = await center.deliveredNotifications().map(\.request)
    center.removeDeliveredNotifications(
      withIdentifiers: there.filter { about.contains($0.about) }.map(\.identifier))
  }

  func badge(_ count: Int) async throws {
    try await UNUserNotificationCenter.current().setBadgeCount(count)
  }

  // The `async` kinds of these two answer from any thread. UIKit ends the app
  // for that when a notification is pressed while Envelope is behind, so both
  // answer from the main thread themselves.

  func userNotificationCenter(
    _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
    withCompletionHandler done: @escaping () -> Void
  ) {
    let work = pressed(response)
    nonisolated(unsafe) let done = done
    Task { @MainActor in
      await work?()
      done()
    }
  }

  /// Passes it on, and gives back what iOS has to wait for.
  private func pressed(_ response: UNNotificationResponse) -> (@Sendable () async -> Void)? {
    let action = response.actionIdentifier
    if action == UNNotificationDismissActionIdentifier { return nil }
    let request = response.notification.request
    let itself = action == UNNotificationDefaultActionIdentifier
    if !itself, let slip = request.content.userInfo["slip"] as? String {
      return { await Post.act(action, slip: slip) }
    }
    ear.say(Said(what: "pressed", about: request.about, action: itself ? "" : action))
    return nil
  }

  /// The shell shows none that nobody needs. What it shows while Envelope is
  /// in front, a reminder, is meant to be seen. Mail that the server was still
  /// telling of is in the list already.
  func userNotificationCenter(
    _ center: UNUserNotificationCenter, willPresent notification: UNNotification,
    withCompletionHandler show: @escaping (UNNotificationPresentationOptions) -> Void
  ) {
    let request = notification.request
    let late =
      request.trigger is UNPushNotificationTrigger && request.content.threadIdentifier == "mail"
    nonisolated(unsafe) let show = show
    Task { @MainActor in show(late ? [] : [.banner, .list, .sound]) }
  }
}

extension UNNotificationRequest {
  /// What it is about, as the shell wrote it.
  var about: String {
    content.userInfo["about"] as? String ?? identifier
  }
}
