import Foundation
import UserNotifications

/// What the server says has happened (crates/envelope-rooms/ROUTES.md has the
/// forms).
public struct Told: Decodable, Sendable {
  public struct Letter: Decodable, Sendable {
    public let from: String
    public let email: String?
    public let subject: String?
    public let snippet: String?
    public let machine: Bool?
  }

  /// So many subjects stand in one notification.
  private static let lines = 4
  /// What several letters leave in theirs, for those that come after them.
  private static let (count, subjects) = ("count", "subjects")

  private let type: String
  private let count: Int?
  private let threads: [Letter]?
  private let title: String?
  private let subject: String?
  private let location: String?
  private let error: String?
  private let dueAt: Double?
  private let start: Double?
  private let slip: String?
  let unread: Int?
  /// What nobody needs any more, by what each is about, and when that was.
  let gone: [String]?
  let at: Double?

  /// Only this device can open it.
  public init?(sealed: String) {
    guard let sealed = Data(base64url: sealed),
      let opened = try? Kept.keys.read(Keys.self)?.open(sealed),
      let told = try? JSONDecoder().decode(Told.self, from: opened)
    else { return nil }
    self = told
  }

  /// The letter, where it is a single one.
  public var letter: Letter? {
    type == "newMail" && count == 1 ? threads?.first : nil
  }

  /// Writes it down as the shell writes its own (notify.rs). False for what
  /// this version does not know. `before` is what is there about the same.
  public func write(
    on note: UNMutableNotificationContent, words: Words, before: UNNotificationContent?,
    now: Date = .now
  ) -> Bool {
    var button = false
    switch type {
    case "newMail":
      note.threadIdentifier = "mail"
      if let letter {
        note.title = letter.from
        note.say(letter.subject, letter.snippet)
        button = true
      } else {
        guard let threads, let count else { return false }
        // Those of a moment ago that nobody has looked at yet are counted in.
        let some = threads.map { $0.subject.trimmed }
        let earlier = before?.userInfo[Self.subjects] as? [String] ?? []
        let subjects = Array((some + earlier).prefix(Self.lines))
        let all = count + (before?.userInfo[Self.count] as? Int ?? 0)
        note.title = words.say("notify.newMessages", "{count} new messages", with: ["count": all])
        note.body = subjects.map { "• \($0)" }.joined(separator: "\n")
        note.userInfo[Self.count] = all
        note.userInfo[Self.subjects] = subjects
      }
    case "followUp":
      note.threadIdentifier = "mail"
      note.title = words.say("notify.noReply", "No reply yet")
      note.say(subject, words.say("notify.followUp", "Follow up on this conversation?"))
    case "taskDue":
      guard let title, let dueAt else { return false }
      let late = Int((now.timeIntervalSince(date(dueAt)) / 60).rounded(.down))
      note.threadIdentifier = "tasks"
      note.title = title
      note.body =
        late < 1
        ? words.say("task.dueNow", "Due now")
        : words.say("task.overdue", "Overdue by {minutes} min", with: ["minutes": late])
      button = true
    case "reminder":
      guard let title, let start else { return false }
      note.threadIdentifier = "calendar"
      note.title = title
      note.body = [until(date(start), now, words), location.trimmed]
        .filter { !$0.isEmpty }.joined(separator: " · ")
    case "sendFailed":
      note.threadIdentifier = "envelope"
      note.title = words.say("notify.notSent", "Message not sent")
      note.body = error ?? ""
    case "sendUnclear":
      note.threadIdentifier = "envelope"
      note.title = words.say("notify.unclear", "Message may not have been sent")
      note.say(
        subject, words.say("notify.unclearText", "Look in Sent before you send it again."))
    default:
      return false
    }
    // Without a slip nobody would do what they say.
    if button, let slip {
      note.categoryIdentifier = note.threadIdentifier
      note.userInfo["slip"] = slip
    }
    if let unread { note.badge = unread as NSNumber }
    if let at { note.userInfo[Shown.at] = at }
    return true
  }
}

extension UNMutableNotificationContent {
  /// A line of its own, and what follows it.
  fileprivate func say(_ line: String?, _ text: String?) {
    let (line, text) = (line.trimmed, text.trimmed)
    (subtitle, body) = text.isEmpty ? ("", line) : (line, text)
  }
}

extension String? {
  fileprivate var trimmed: String {
    self?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
  }
}

private func date(_ ms: Double) -> Date {
  Date(timeIntervalSince1970: ms / 1000)
}

private func until(_ start: Date, _ now: Date, _ words: Words) -> String {
  // It was on its way for a moment: of ten minutes, nine and a bit are left.
  let minutes = Int((start.timeIntervalSince(now) / 60).rounded())
  let (hours, rest) = minutes.quotientAndRemainder(dividingBy: 60)
  return switch minutes {
  // It came late, to a phone that was off: when it began, not "now".
  case ..<(-5): start.formatted(date: .omitted, time: .shortened)
  case ...0: words.say("reminder.now", "Starting now")
  case 1: words.say("reminder.inOneMinute", "In 1 minute")
  case ..<60: words.say("reminder.inMinutes", "In {minutes} minutes", with: ["minutes": minutes])
  default:
    rest == 0
      ? words.say("reminder.inWholeHours", "In {hours} h", with: ["hours": hours])
      : words.say(
        "reminder.inHours", "In {hours} h {minutes} min",
        with: ["hours": hours, "minutes": rest])
  }
}
