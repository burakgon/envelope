import BackgroundTasks
import Network
import UIKit

/// Looks for mail while nobody looks at Envelope: now and then, when iOS says
/// so, which learns when somebody uses to look.
final class Background: @unchecked Sendable {
  private static let name = "io.github.burakgon.Envelope.look"
  /// iOS lets it last half a minute.
  private static let longest: Duration = .seconds(25)

  private let ear: Ear
  private let lock = NSLock()
  private var turns: [Int: BGTask] = [:]
  private var last = 0

  init(ear: Ear) {
    self.ear = ear
    BGTaskScheduler.shared.register(forTaskWithIdentifier: Self.name, using: nil) {
      [weak self] task in self?.look(task)
    }
  }

  @MainActor func watch() {
    let center = NotificationCenter.default
    center.addObserver(
      forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: .main
    ) { [weak self] _ in
      self?.plan()
      MainActor.assumeIsolated { Background.finish() }
    }
  }

  private func plan() {
    let request = BGAppRefreshTaskRequest(identifier: Self.name)
    request.earliestBeginDate = Date(timeIntervalSinceNow: 15 * 60)
    try? BGTaskScheduler.shared.submit(request)
  }

  private func look(_ task: BGTask) {
    plan()
    let turn = lock.withLock {
      last += 1
      turns[last] = task
      return last
    }
    task.expirationHandler = { [weak self] in self?.looked(turn, whole: false) }
    ear.say(Said(what: "look", turn: turn))
    Task { [weak self] in
      try? await Task.sleep(for: Self.longest)
      self?.looked(turn)
    }
  }

  func looked(_ turn: Int, whole: Bool = true) {
    lock.withLock { turns.removeValue(forKey: turn) }?.setTaskCompleted(success: whole)
  }

  /// A letter just sent gets some seconds to be on its way.
  @MainActor private static func finish() {
    var id = UIBackgroundTaskIdentifier.invalid
    let end = {
      guard id != .invalid else { return }
      UIApplication.shared.endBackgroundTask(id)
      id = .invalid
    }
    id = UIApplication.shared.beginBackgroundTask(withName: "finish", expirationHandler: end)
    Task {
      try? await Task.sleep(for: .seconds(10))
      end()
    }
  }
}

/// Says when the phone has another network.
final class Reach: @unchecked Sendable {
  private let ear: Ear
  private let monitor = NWPathMonitor()
  private var before: String?

  init(ear: Ear) {
    self.ear = ear
  }

  func watch() {
    guard monitor.pathUpdateHandler == nil else { return }
    monitor.pathUpdateHandler = { [weak self] path in
      guard let self else { return }
      let there = path.status == .satisfied
      let now = there ? path.availableInterfaces.first?.name ?? "one" : "none"
      defer { before = now }
      // The first word is about how it was all along.
      guard let before, before != now else { return }
      ear.say(Said(what: "network", available: there))
    }
    monitor.start(queue: DispatchQueue(label: "envelope.network"))
  }
}
