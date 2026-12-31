import UIKit
import WebKit

/// How smoothly the page moves: as many pictures a second as the screen shows.
///
/// WebKit keeps every page to about 60 of them, also on a screen that shows
/// twice as many. That is a setting, which Safari has among those for
/// developers. An app has none for it, so it is asked for here by its name.
/// Where there is none of that name, all stays as it was. To an app on an
/// iPhone the screen gives more than 60 only if that says so itself
/// (`CADisableMinimumFrameDurationOnPhone` in Info.ios.plist).
///
/// Without the limit WebKit takes every screen for one of 120. Where it isn't,
/// or saves power, a page would get half of what it has with the limit. So
/// that goes only on a fast screen, and only as long as it is fast.
@MainActor
final class Frames {
  /// What the setting is called, and maybe something behind it.
  private static let name = "PreferPageRenderingUpdatesNear60FPS"
  private static let turns = NSSelectorFromString("_setEnabled:forFeature:")
  private typealias Turns = @convention(c) (NSObject, Selector, ObjCBool, NSObject) -> Void

  private weak var web: WKWebView?
  private let setting: NSObject
  private var limited = true

  /// Before anything is loaded. Nothing if this WebKit has no such setting.
  init?(_ web: WKWebView) {
    let all = NSSelectorFromString("_features")
    let key = NSSelectorFromString("key")
    guard WKPreferences.responds(to: all), WKPreferences.instancesRespond(to: Self.turns),
      let features = (WKPreferences.self as AnyObject).perform(all)?.takeUnretainedValue()
        as? [NSObject],
      let setting = features.first(where: { feature in
        feature.responds(to: key)
          && (feature.value(forKey: "key") as? String)?.hasPrefix(Self.name) == true
      })
    else { return nil }
    self.web = web
    self.setting = setting
    look()
    if limited { return }
    // How fast the screen is the page hears only as it comes into a window. It
    // is in one already, and heard of 60 there, whatever the screen can do.
    if let around = web.superview, let at = around.subviews.firstIndex(of: web) {
      web.removeFromSuperview()
      around.insertSubview(web, at: at)
    }
  }

  /// Looks at the screen again, and whether it has to save power.
  func look() {
    guard let web, let screen = web.window?.screen else { return }
    let slow = screen.maximumFramesPerSecond <= 60 || ProcessInfo.processInfo.isLowPowerModeEnabled
    let preferences: NSObject = web.configuration.preferences
    guard slow != limited, let method = preferences.method(for: Self.turns) else { return }
    unsafeBitCast(method, to: Turns.self)(preferences, Self.turns, ObjCBool(slow), setting)
    limited = slow
  }
}
