import ObjectiveC
import Told
import UIKit

/// Where Apple reaches this device: the server can tell of what happens while
/// Envelope does not run then. What it sends is sealed for this device alone,
/// and a part of Envelope opens it here (Told/Service).
@MainActor final class Post {
  private nonisolated static let server = "noticesServer"
  /// The one that Tauri made, for as long as the app runs.
  private static var delegate: (any UIApplicationDelegate)?

  private let ear: Ear

  nonisolated init(ear: Ear) {
    self.ear = ear
    // iOS may have started Envelope only for something that shows nothing, and
    // hands it over right then.
    NotificationCenter.default.addObserver(
      forName: UIApplication.didFinishLaunchingNotification, object: nil, queue: nil
    ) { _ in MainActor.assumeIsolated { self.listen() } }
  }

  /// Asks Apple for an address, which comes with `Said`.
  func begin(server: String) {
    UserDefaults.standard.set(server, forKey: Self.server)
    listen()
    UIApplication.shared.registerForRemoteNotifications()
  }

  func end() {
    UIApplication.shared.unregisterForRemoteNotifications()
    Kept.keys.forget()
  }

  /// Apple answers the delegate of the app. Tauri's does not know these.
  private func listen() {
    let app = UIApplication.shared
    guard Self.delegate == nil, let delegate = app.delegate else { return }
    let came: @convention(block) (AnyObject, UIApplication, NSData) -> Void = {
      [ear] _, _, token in ear.say(Self.came(token as Data))
    }
    let failed: @convention(block) (AnyObject, UIApplication, NSError) -> Void = {
      [ear] _, _, error in ear.say(Said(what: "push", why: error.localizedDescription))
    }
    // What shows nothing: something was read on another device, or is done.
    let quiet:
      @convention(block) (
        AnyObject, UIApplication, NSDictionary, @escaping (UIBackgroundFetchResult) -> Void
      ) -> Void = { _, _, info, done in
        let told = (info["sealed"] as? String).flatMap(Told.init(sealed:))
        Task { @MainActor in
          await told?.takeBack()
          done(told == nil ? .noData : .newData)
        }
      }
    let kind: AnyClass = type(of: delegate)
    class_addMethod(
      kind,
      #selector(
        UIApplicationDelegate.application(_:didRegisterForRemoteNotificationsWithDeviceToken:)),
      imp_implementationWithBlock(came), "v@:@@")
    class_addMethod(
      kind,
      #selector(
        UIApplicationDelegate.application(_:didFailToRegisterForRemoteNotificationsWithError:)),
      imp_implementationWithBlock(failed), "v@:@@")
    class_addMethod(
      kind,
      #selector(
        UIApplicationDelegate.application(_:didReceiveRemoteNotification:fetchCompletionHandler:)),
      imp_implementationWithBlock(quiet), "v@:@@@?")
    // UIKit looks only once at what a delegate knows.
    Self.delegate = delegate
    app.delegate = nil
    app.delegate = delegate
  }

  /// The keys stay the same: what is on its way can be opened, too.
  private static func came(_ token: Data) -> Said {
    do {
      let keys = Kept.keys.read() ?? Keys()
      try Kept.keys.write(keys)
      let (p256dh, auth) = try keys.said()
      let name = token.map { String(format: "%02x", $0) }.joined()
      let endpoint = "https://\(host)/3/device/\(name)"
      return Said(what: "push", to: .init(endpoint: endpoint, p256dh: p256dh, auth: auth))
    } catch {
      return Said(what: "push", why: "no keys: \(error)")
    }
  }

  /// Apple has another one for those who are making an app. Which it is stands
  /// in what the app was signed with, and what comes from the shop has none.
  private static let host: String = {
    #if targetEnvironment(simulator)
      let making = true
    #else
      let making = profile()?["aps-environment"] as? String == "development"
    #endif
    return making ? "api.sandbox.push.apple.com" : "api.push.apple.com"
  }()

  private static func profile() -> [String: Any]? {
    guard let file = Bundle.main.url(forResource: "embedded", withExtension: "mobileprovision"),
      let signed = try? Data(contentsOf: file),
      let start = signed.range(of: Data("<?xml".utf8)),
      let end = signed.range(of: Data("</plist>".utf8), in: start.lowerBound..<signed.endIndex),
      let all = try? PropertyListSerialization.propertyList(
        from: signed[start.lowerBound..<end.upperBound], format: nil) as? [String: Any]
    else { return nil }
    return all["Entitlements"] as? [String: Any]
  }

  /// What a button of a notification stands for, done by the server. Its slip
  /// says for whom: nobody needs to be signed in, nor the shell to be there.
  nonisolated static func act(_ action: String, slip: String) async {
    guard let server = UserDefaults.standard.string(forKey: Self.server),
      let url = URL(string: server)?.appending(path: "api/push/act/\(action)")
    else { return }
    var request = URLRequest(url: url, timeoutInterval: 15)
    request.httpMethod = "POST"
    request.setValue("Slip \(slip)", forHTTPHeaderField: "Authorization")
    if let (_, answer) = try? await URLSession.shared.data(for: request),
      let status = (answer as? HTTPURLResponse)?.statusCode, status < 500, status != 429
    {
      return
    }
    // iOS does it as soon as there is a network, whether Envelope runs or not.
    let later = URLSessionConfiguration.background(withIdentifier: "act.\(UUID().uuidString)")
    later.sessionSendsLaunchEvents = false
    let session = URLSession(configuration: later)
    session.downloadTask(with: request).resume()
    session.finishTasksAndInvalidate()
  }
}
