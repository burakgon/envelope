import UIKit

/// The window as the interface lays itself out in it
/// (src/lib/stores/shape.svelte.ts), in points.
struct Shape: Encodable, Equatable {
  struct Box: Encodable, Equatable {
    var x = 0.0
    var y = 0.0
    var w = 0.0
    var h = 0.0

    init(_ frame: CGRect) {
      (x, y) = (frame.minX, frame.minY)
      (w, h) = (frame.width, frame.height)
    }
  }

  /// What is not ours at each edge, for the system or for a round corner.
  var top = 0.0
  var right = 0.0
  var bottom = 0.0
  var left = 0.0
  /// The edge with the system's column: its clock, and below that the place
  /// for an app's buttons.
  var bar: String?
  /// How far down the system's own part of that column goes.
  var under = 0.0
  /// Where the screen folds, if it does.
  var folds: [Box] = []
  /// It stands half open.
  var half = false
  /// How far it is open, from 0 to 180 degrees. Only a phone that folds knows.
  var angle: Double?
}

/// Lies over the page, unseen, and follows how the window changes.
final class ShapeView: UIView {
  private let tell: (Shape) -> Void
  private(set) var shape = Shape()
  /// It has been looked at.
  private(set) var known = false
  private var angle: Double?
  private var half = false

  init(tell: @escaping (Shape) -> Void) {
    self.tell = tell
    super.init(frame: .zero)
    isUserInteractionEnabled = false
    accessibilityElementsHidden = true
    autoresizingMask = [.flexibleWidth, .flexibleHeight]
    if #available(iOS 27.1, *) {
      registerForTraitChanges(UITraitCollection.systemTraitsAffectingVerticalBarEdge) {
        (view: ShapeView, _) in view.look()
      }
      addInteraction(
        UIHingeInteraction { [weak self] _, update in
          guard let self else { return }
          angle = update.hinge.map { $0.angle * 180 / .pi }
          half = update.hinge?.status == .partiallyOpen
          look()
        })
    }
  }

  required init?(coder: NSCoder) { fatalError("made in code only") }

  override func safeAreaInsetsDidChange() {
    super.safeAreaInsetsDidChange()
    look()
  }

  override func layoutSubviews() {
    super.layoutSubviews()
    look()
  }

  /// Says how the window is, if that is not how it was.
  func look() {
    guard window != nil, bounds.width > 0 else { return }
    known = true
    var now = Shape()
    (now.top, now.right) = (safeAreaInsets.top, safeAreaInsets.right)
    (now.bottom, now.left) = (safeAreaInsets.bottom, safeAreaInsets.left)
    now.angle = angle
    if #available(iOS 27.1, *) {
      column(&now)
      let folds = reservedRegions(kind: .division, options: .includeInactive)
      now.folds = folds.map { Shape.Box($0.frame) }
      now.half = half && folds.contains(where: \.isActive)
    }
    guard now != shape else { return }
    shape = now
    tell(now)
  }

  /// The system's column at one of the sides, and how much of it is taken.
  @available(iOS 27.1, *)
  private func column(_ now: inout Shape) {
    let right: Bool
    switch traitCollection.verticalBarEdge {
    case .leading: right = effectiveUserInterfaceLayoutDirection == .rightToLeft
    case .trailing: right = effectiveUserInterfaceLayoutDirection == .leftToRight
    default: return
    }
    let width = right ? now.right : now.left
    // The edge is known a moment before the insets follow.
    guard width > 0 else { return }
    now.bar = right ? "right" : "left"
    let strip = CGRect(x: right ? bounds.width - width : 0, y: 0, width: width, height: bounds.height)
    let taken = reservedRegions(kind: .occlusion).map(\.frame)
      .filter { $0.intersects(strip) && $0.minY < bounds.height / 2 }
    now.under = Double(taken.map(\.maxY).max() ?? 0)
  }
}
