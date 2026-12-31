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
    await UNUserNotificationCenter.current().deliveredNotifications().map(\.request.identifier)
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

  func take(back about: [String]) {
    UNUserNotificationCenter.current().removeDeliveredNotifications(withIdentifiers: about)
  }

  func badge(_ count: Int) async throws {
    try await UNUserNotificationCenter.current().setBadgeCount(count)
  }

  func userNotificationCenter(
    _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse
  ) async {
    let action = response.actionIdentifier
    if action == UNNotificationDismissActionIdentifier { return }
    let about = response.notification.request.content.userInfo["about"] as? String ?? ""
    let itself = action == UNNotificationDefaultActionIdentifier
    ear.say(Said(what: "pressed", about: about, action: itself ? "" : action))
  }

  /// The shell shows none that nobody needs. What it shows while Envelope is
  /// in front, a reminder, is meant to be seen.
  func userNotificationCenter(
    _ center: UNUserNotificationCenter, willPresent notification: UNNotification
  ) async -> UNNotificationPresentationOptions {
    [.banner, .list, .sound]
  }
}
