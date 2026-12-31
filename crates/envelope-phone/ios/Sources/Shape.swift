import UIKit

/// The window as the interface lays itself out in it (src/look/phone/shape.ts),
/// in points.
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

  var w = 0.0
  var h = 0.0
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
  var fold: Box?
  /// It stands half open.
  var half = false
  /// How far it is open, from 0 to 180 degrees.
  var angle: Double?
  /// iPad and iPhone, for what they have no other word for.
  var kind = "ios"
}

/// Lies over the page, unseen, and follows how the window changes.
final class ShapeView: UIView {
  private let tell: (Shape) -> Void
  private(set) var shape = Shape()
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
    var now = Shape()
    (now.w, now.h) = (bounds.width, bounds.height)
    (now.top, now.right) = (safeAreaInsets.top, safeAreaInsets.right)
    (now.bottom, now.left) = (safeAreaInsets.bottom, safeAreaInsets.left)
    now.angle = angle
    if #available(iOS 27.1, *) {
      column(&now)
      if let fold = reservedRegions(kind: .division, options: .includeInactive).first {
        now.fold = Shape.Box(fold.frame)
        now.half = half && fold.isActive
      }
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
    let strip = CGRect(x: right ? now.w - width : 0, y: 0, width: width, height: now.h)
    let taken = reservedRegions(kind: .occlusion).map(\.frame)
      .filter { $0.intersects(strip) && $0.minY < now.h / 2 }
    now.under = Double(taken.map(\.maxY).max() ?? 0)
  }
}
