import UserNotifications

/// Opens what the server sends, before iOS shows it. iOS runs this for a
/// moment each time, without Envelope.
final class Service: UNNotificationServiceExtension {
  override func didReceive(
    _ request: UNNotificationRequest,
    withContentHandler show: @escaping (UNNotificationContent) -> Void
  ) {
    let came = request.content
    guard let note = came.mutableCopy() as? UNMutableNotificationContent,
      let told = (came.userInfo["sealed"] as? String).flatMap(Told.init(sealed:))
    else {
      // As when nobody has unlocked the device since its start: what the
      // server wrote around it says only that there is something.
      return show(came)
    }
    note.userInfo["sealed"] = nil
    let about = came.userInfo["about"] as? String
    // iOS has nothing more to do with them until it is shown one.
    nonisolated(unsafe) let (shows, written, sent) = (show, note, came)
    UNUserNotificationCenter.current().getDeliveredNotifications { all in
      let before = all.map(\.request.content).first { $0.userInfo["about"] as? String == about }
      let counts = told.isGone(about) ? nil : before
      nonisolated(unsafe) let shown =
        told.write(on: written, words: .kept(), before: counts) ? written : sent
      let old = told.old(among: all.map(Shown.init), besides: about)
      if old.isEmpty { return shows(shown) }
      let center = UNUserNotificationCenter.current()
      center.removeDeliveredNotifications(withIdentifiers: old)
      // iOS ends this once something shows. When it answers, they are gone.
      center.getDeliveredNotifications { _ in shows(shown) }
    }
  }
}
