import UIKit
import WebKit

/// The page that Envelope's interface is, and what it needs of the window
/// around it.
@MainActor
final class Page {
  private weak var web: WKWebView?
  private var shape: ShapeView?
  private let hand = Hand()
  /// The interface was given the shape, and is told how it changes.
  private var told = false
  /// What iOS shows while it starts an app, until there is a page to see.
  private var curtain: UIView?

  init(web: WKWebView, ear: Ear) {
    self.web = web
    let view = ShapeView { [weak self] shape in self?.tell(shape) }
    shape = view
    view.frame = web.bounds
    web.addSubview(view)
    let curtain = UIView(frame: web.bounds)
    curtain.backgroundColor = UIColor(named: "Ground")
    curtain.autoresizingMask = [.flexibleWidth, .flexibleHeight]
    web.addSubview(curtain)
    self.curtain = curtain
    // Whoever waits for so long would rather see that something is wrong.
    Task { [weak self] in
      try? await Task.sleep(for: .seconds(5))
      self?.appear()
    }
    // The interface scrolls what it scrolls itself.
    web.scrollView.isScrollEnabled = false
    web.scrollView.bounces = false
    web.scrollView.contentInsetAdjustmentBehavior = .never
    web.allowsLinkPreview = false
    #if DEBUG
      web.isInspectable = true
    #endif
    let center = NotificationCenter.default
    for (name, yes) in [
      (UIApplication.didBecomeActiveNotification, true),
      (UIApplication.willResignActiveNotification, false),
    ] {
      center.addObserver(forName: name, object: nil, queue: .main) { _ in
        ear.say(Said(what: "front", yes: yes))
      }
    }
  }

  var window: UIWindow? { web?.window }

  func appear() {
    guard let curtain else { return }
    self.curtain = nil
    UIView.animate(withDuration: 0.22, delay: 0, options: [.curveEaseOut]) {
      curtain.alpha = 0
    } completion: { _ in curtain.removeFromSuperview() }
  }

  private func tell(_ shape: Shape) {
    guard told, let json = try? JSONEncoder().encode(shape) else { return }
    let text = String(decoding: json, as: UTF8.self)
    web?.evaluateJavaScript("window.onshape?.(\(text))")
  }

  /// The shape of the window, waited for at the very start.
  func shaped() async -> Shape? {
    for _ in 0..<60 {
      if let shape, shape.known {
        told = true
        return shape.shape
      }
      try? await Task.sleep(for: .milliseconds(16))
    }
    told = true
    return shape?.shape
  }

  /// Dark or light as Envelope is: the clock, the keyboard, the system's
  /// sheets. `auto`: as the phone is, which the page then follows, too.
  func dress(dark: Bool, auto: Bool) {
    window?.overrideUserInterfaceStyle = auto ? .unspecified : dark ? .dark : .light
  }

  func touch(_ kind: String) {
    guard let web else { return }
    hand.touch(kind, on: web)
  }

  /// Shows something of the system's over the page. False without a window.
  @discardableResult
  func show(_ controller: UIViewController) -> Bool {
    guard var top = window?.rootViewController else { return false }
    while let next = top.presentedViewController, !next.isBeingDismissed { top = next }
    if let sheet = controller.popoverPresentationController, let web {
      sheet.sourceView = web
      sheet.sourceRect = CGRect(x: web.bounds.midX, y: web.bounds.midY, width: 1, height: 1)
      sheet.permittedArrowDirections = []
    }
    top.present(controller, animated: true)
    return true
  }
}

/// What fingers feel. The generators stay warm for a moment, so that what is
/// felt comes with what is seen.
@MainActor
final class Hand {
  private var made: [UIImpactFeedbackGenerator.FeedbackStyle: UIImpactFeedbackGenerator] = [:]
  private var turn: UISelectionFeedbackGenerator?
  private var word: UINotificationFeedbackGenerator?

  func touch(_ kind: String, on view: UIView) {
    switch kind {
    case "tick":
      let turn = turn ?? UISelectionFeedbackGenerator(view: view)
      self.turn = turn
      turn.selectionChanged()
      turn.prepare()
    case "done", "no":
      let word = word ?? UINotificationFeedbackGenerator(view: view)
      self.word = word
      word.notificationOccurred(kind == "done" ? .success : .warning)
    case "soft": impact(.soft, 0.7, view)
    case "firm": impact(.rigid, 0.9, view)
    default: impact(.light, 0.8, view)
    }
  }

  private func impact(
    _ style: UIImpactFeedbackGenerator.FeedbackStyle, _ strength: Double, _ view: UIView
  ) {
    let one = made[style] ?? UIImpactFeedbackGenerator(style: style, view: view)
    made[style] = one
    one.impactOccurred(intensity: strength)
    one.prepare()
  }
}
