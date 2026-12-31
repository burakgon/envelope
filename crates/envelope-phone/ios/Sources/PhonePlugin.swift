import Tauri
import Told
import UIKit
import WebKit

/// Something that the phone says by itself (`Said` in lib.rs).
struct Said: Encodable, Sendable {
  var what: String
  var yes: Bool? = nil
  var available: Bool? = nil
  var about: String? = nil
  var action: String? = nil
  var turn: Int? = nil
  var to: PushTo? = nil
  var why: String? = nil
}

/// Where a server can send notifications, as browsers say it.
struct PushTo: Encodable, Sendable {
  let endpoint: String
  let p256dh: String
  let auth: String
}

/// What the shell asks of the phone, by the names it has in lib.rs, and what
/// the interface asks of it directly. What is `async` also `throws`: Tauri
/// waits for an error of each, and would find something else in its place.
final class PhonePlugin: Plugin, @unchecked Sendable {
  private let ear = Ear()
  @MainActor private lazy var browser = Browser()
  @MainActor private lazy var files = Files()
  private let post: Post
  private let notices: Notices
  private let background: Background
  private let reach: Reach
  /// "iPhone": more iOS tells nobody. It is asked for while the shell begins,
  /// and waits for the answer on the main thread.
  private let called = MainActor.assumeIsolated { UIDevice.current.name }
  /// The page of the window there is.
  @MainActor private var page: Page?

  override init() {
    // Before iOS has begun with the app: what it was started for, a
    // notification that was pressed for one, is told only to who listens then.
    notices = Notices(ear: ear)
    post = Post(ear: ear)
    background = Background(ear: ear)
    reach = Reach(ear: ear)
    super.init()
  }

  override func load(webview: WKWebView) {
    MainActor.assumeIsolated {
      page = Page(web: webview, ear: ear)
      reach.watch()
      background.watch()
    }
  }

  // MARK: What the shell asks

  struct Listen: Decodable { let to: Channel }

  @objc func listen(_ invoke: Invoke) throws {
    ear.speak(to: try invoke.parseArgs(Listen.self).to)
    invoke.resolve()
  }

  @objc func name(_ invoke: Invoke) {
    invoke.resolve(["name": called])
  }

  struct Visit: Decodable {
    let url: URL
    let back: String
  }

  @objc @MainActor func visit(_ invoke: Invoke) async throws {
    let visit = try invoke.parseArgs(Visit.self)
    do {
      let address = try await browser.visit(visit.url, back: visit.back, over: page?.window)
      invoke.resolve(["address": address.absoluteString])
    } catch is CancellationError {
      invoke.reject("Cancelled", code: "cancelled")
    } catch {
      invoke.reject(error.localizedDescription)
    }
  }

  @objc @MainActor func leave(_ invoke: Invoke) async throws {
    browser.leave()
    invoke.resolve()
  }

  struct Open: Decodable { let url: URL }

  @objc @MainActor func open(_ invoke: Invoke) async throws {
    let url = try invoke.parseArgs(Open.self).url
    if await UIApplication.shared.open(url) {
      invoke.resolve()
    } else {
      invoke.reject("No app on this phone opens this.")
    }
  }

  struct Shown: Decodable { let file: String }

  @objc @MainActor func show(_ invoke: Invoke) async throws {
    let file = URL(filePath: try invoke.parseArgs(Shown.self).file)
    guard let page, page.show(files.preview(file)) else {
      return invoke.reject("There is no window to show this in.")
    }
    invoke.resolve()
  }

  struct Keep: Decodable { let files: [String] }

  @objc @MainActor func keep(_ invoke: Invoke) async throws {
    let all = try invoke.parseArgs(Keep.self).files.map { URL(filePath: $0) }
    guard let page else { return invoke.reject("There is no window to show this in.") }
    let kept = await files.keep(all) { page.show($0) }
    invoke.resolve(["kept": kept])
  }

  @objc func mayNotify(_ invoke: Invoke) async throws {
    invoke.resolve(["may": await notices.may()])
  }

  /// iOS asks only once.
  @objc func askToNotify(_ invoke: Invoke) async throws {
    invoke.resolve(["yes": await notices.ask()])
  }

  @objc @MainActor func notifySettings(_ invoke: Invoke) async throws {
    if let url = URL(string: UIApplication.openNotificationSettingsURLString) {
      await UIApplication.shared.open(url)
    }
    invoke.resolve()
  }

  /// Only Android has names for them.
  @objc func sorts(_ invoke: Invoke) {
    invoke.resolve()
  }

  @objc func notify(_ invoke: Invoke) async throws {
    try await notices.show(try invoke.parseArgs(Note.self))
    invoke.resolve()
  }

  @objc func notified(_ invoke: Invoke) async throws {
    invoke.resolve(["about": await notices.shown()])
  }

  struct About: Decodable { let about: [String] }

  @objc func unnotify(_ invoke: Invoke) async throws {
    await notices.take(back: try invoke.parseArgs(About.self).about)
    invoke.resolve()
  }

  struct Badge: Decodable { let count: Int }

  @objc func badge(_ invoke: Invoke) async throws {
    try await notices.badge(try invoke.parseArgs(Badge.self).count)
    invoke.resolve()
  }

  /// The key is for browsers: Apple has its own way to know the server.
  struct Push: Decodable {
    let key: String?
    let server: String
  }

  @objc @MainActor func push(_ invoke: Invoke) async throws {
    let push = try invoke.parseArgs(Push.self)
    if push.key == nil { post.end() } else { post.begin(server: push.server) }
    invoke.resolve()
  }

  struct Say: Decodable { let words: [String: String] }

  /// What notifications say in the language of the interface, for those that
  /// come while the shell does not run.
  @objc func words(_ invoke: Invoke) async throws {
    let words = try invoke.parseArgs(Say.self).words
    await notices.name(Words(words))
    try Kept.words.write(words)
    invoke.resolve()
  }

  struct Looked: Decodable { let turn: Int }

  @objc @MainActor func looked(_ invoke: Invoke) async throws {
    background.looked(try invoke.parseArgs(Looked.self).turn)
    invoke.resolve()
  }

  // MARK: What the interface asks

  struct Touch: Decodable { let kind: String }

  @objc @MainActor func touch(_ invoke: Invoke) async throws {
    page?.touch(try invoke.parseArgs(Touch.self).kind)
    invoke.resolve()
  }

  struct Dress: Decodable {
    let dark: Bool
    let auto: Bool
    let night: Bool
  }

  @objc @MainActor func dress(_ invoke: Invoke) async throws {
    let dress = try invoke.parseArgs(Dress.self)
    page?.dress(dark: dress.dark, auto: dress.auto, night: dress.night)
    invoke.resolve()
  }

  /// There is something to see.
  @objc @MainActor func shown(_ invoke: Invoke) async throws {
    page?.appear()
    invoke.resolve()
  }

  /// The shape of the window, once it has one.
  @objc @MainActor func shaped(_ invoke: Invoke) async throws {
    invoke.resolve(await page?.shaped() ?? Shape())
  }
}

@_cdecl("init_plugin_phone")
func initPlugin() -> Plugin {
  PhonePlugin()
}

/// Passes on to the shell what the phone says, and keeps what it said before
/// the shell listened.
final class Ear: @unchecked Sendable {
  private let lock = NSLock()
  private var to: Channel?
  private var waiting: [Said] = []

  func speak(to channel: Channel) {
    let before = lock.withLock {
      to = channel
      defer { waiting = [] }
      return waiting
    }
    before.forEach(say)
  }

  func say(_ said: Said) {
    let to = lock.withLock {
      if self.to == nil { waiting.append(said) }
      return self.to
    }
    try? to?.send(said)
  }
}
