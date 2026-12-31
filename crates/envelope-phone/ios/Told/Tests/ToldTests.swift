import Foundation
import Testing
import UserNotifications

@testable import Told

@Suite struct Sealed {
  /// The example of RFC 8291, section 5.
  let keys = Keys(
    key: Data(base64url: "q1dXpw3UpT5VOmu_cf_v6ih07Aems3njxI-JWgLcM94")!,
    secret: Data(base64url: "BTBZMqHH6r4Tts7J_aSIgg")!)
  let sealed = Data(
    base64url: """
      DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_\
      yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN
      """)!

  @Test func opens() throws {
    let opened = try keys.open(sealed)
    #expect(String(decoding: opened, as: UTF8.self) == "When I grow up, I want to be a watermelon")
    let said = try keys.said()
    #expect(
      said.p256dh
        == "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4"
    )
    #expect(said.auth == "BTBZMqHH6r4Tts7J_aSIgg")
  }

  /// Sealed by our own server (crates/envelope-rooms/src/push.rs).
  @Test func opensWhatTheServerSends() throws {
    let sent = Data(
      base64url: """
        Zl4Ju_-9ItrlMIE6gI6-1AAAAPRBBJ8QOHmCtM-4xMQ9LQOATBsi48fCVulyleydzq1EizostUZgPRKSlYM1BMv-0i\
        LTLxLzqhxu20cxN8w8l7kg7eYhD03Nqgtkp9VUp3dYnStVvmXD0X69nOgEYIY65hQHcS9CnIekHK13SFth2zhK6eZG\
        YGuAgm8od52E2WgPgqg7O7qubMvUfunbgwL6a8iXw1pFxb3YGLY8kTflTd9qZb6uFNKtFaxh0L78EdubtZYTmtjAWB\
        U7ed8fs9JTGcHkFF1NM-Q3fQbSymMV6qcwotcAOgENlfoNRHEs_alTTzNgbHRgbWAWwhi5JQK637f22WFvYC8UVQD9\
        GGZYEsvXDAjGJwGMTdmCfHitKOfIteK5pHHcDV-_I4Hr-CHWHDePiXvpTA_1PavzRVLP-dYh_Y3C1EOh
        """)!
    let told = try JSONDecoder().decode(Told.self, from: keys.open(sent))
    #expect(told.letter?.from == "Maya Chen")
    #expect(told.letter?.subject == "Öğle yemeği")
  }

  @Test func opensNothingElse() {
    var changed = sealed
    changed[changed.count - 1] ^= 1
    #expect(throws: (any Error).self) { try keys.open(changed) }
    #expect(throws: (any Error).self) { try Keys().open(sealed) }
    for length in [0, 20, 86, 102] {
      #expect(throws: (any Error).self) { try keys.open(sealed.prefix(length)) }
    }
  }

  @Test func staysTheSameWhenKept() throws {
    let kept = try JSONDecoder().decode(Keys.self, from: JSONEncoder().encode(keys))
    #expect(try kept.open(sealed).count == 41)
  }
}

@Suite struct Written {
  let words = Words(["native.notify.newMessages": "{count} yeni ileti", "native.task.dueNow": ""])
  let now = Date(timeIntervalSince1970: 1_767_180_000)

  func write(_ json: String, before: UNNotificationContent? = nil) throws
    -> UNMutableNotificationContent?
  {
    let told = try JSONDecoder().decode(Told.self, from: Data(json.utf8))
    let note = UNMutableNotificationContent()
    note.body = "Something new"
    return told.write(on: note, words: words, before: before, now: now) ? note : nil
  }

  @Test func aLetter() throws {
    let note = try #require(
      try write(
        """
        {"type":"newMail","accountId":1,"count":1,"unread":7,"slip":"abc","silent":false,"at":1,
        "threads":[{"id":812,"from":"Maya Chen","email":"maya@example.com","subject":" Lunch? ","snippet":"At one"}]}
        """))
    #expect((note.title, note.subtitle, note.body) == ("Maya Chen", "Lunch?", "At one"))
    #expect((note.threadIdentifier, note.categoryIdentifier) == ("mail", "mail"))
    #expect(note.userInfo["slip"] as? String == "abc")
    #expect(note.badge == 7)
  }

  /// iOS shows none without a text.
  @Test func aLetterOfWhichTheListShowsNoLines() throws {
    let note = try #require(
      try write(
        #"{"type":"newMail","count":1,"threads":[{"from":"Maya","subject":"Lunch?","snippet":null}]}"#
      ))
    #expect((note.title, note.subtitle, note.body) == ("Maya", "", "Lunch?"))
    // Nobody would do what the buttons say.
    #expect(note.categoryIdentifier.isEmpty)
    #expect(note.badge == nil)
  }

  @Test func severalAndMoreOfThem() throws {
    let some = #"{"type":"newMail","count":3,"threads":[{"from":"A","subject":"One"},{"from":"B","subject":"Two"},{"from":"C","subject":"Three"}]}"#
    let first = try #require(try write(some))
    #expect(first.title == "3 yeni ileti")
    #expect(first.body == "• One\n• Two\n• Three")
    let more = #"{"type":"newMail","count":2,"threads":[{"from":"D","subject":"Four"},{"from":"E","subject":"Five"}]}"#
    let second = try #require(try write(more, before: first))
    #expect(second.title == "5 yeni ileti")
    #expect(second.body == "• Four\n• Five\n• One\n• Two")
    #expect(second.categoryIdentifier.isEmpty)
  }

  @Test(arguments: [
    (-6.0, ""), (-1, "Starting now"), (0.4, "Starting now"), (1, "In 1 minute"),
    (9.6, "In 10 minutes"), (60, "In 1 h"), (90, "In 1 h 30 min"),
  ])
  func aReminder(minutes: Double, says: String) throws {
    let start = (now.timeIntervalSince1970 + minutes * 60) * 1000
    let json = #"{"type":"reminder","eventId":3,"title":"Dentist","start":\#(start),"location":"Main St 1"}"#
    let note = try #require(try write(json))
    #expect(note.title == "Dentist")
    #expect(note.threadIdentifier == "calendar")
    let when = note.body.replacing(" · Main St 1", with: "")
    if says.isEmpty { #expect(when.contains(":")) } else { #expect(when == says) }
  }

  @Test func theRest() throws {
    let due = now.timeIntervalSince1970 * 1000
    let task = try write(#"{"type":"taskDue","taskId":7,"title":"Pay","dueAt":\#(due),"slip":"s"}"#)
    #expect(task?.body == "Due now")
    #expect(task?.categoryIdentifier == "tasks")
    let late = try write(#"{"type":"taskDue","taskId":7,"title":"Pay","dueAt":\#(due - 200_000)}"#)
    #expect(late?.body == "Overdue by 3 min")
    let quiet = try write(#"{"type":"followUp","threadId":812,"subject":"Offer","silent":true}"#)
    #expect(quiet?.title == "No reply yet" && quiet?.subtitle == "Offer")
    #expect(try write(#"{"type":"sendFailed","outboxId":4,"error":"No such person"}"#)?.body == "No such person")
    #expect(try write(#"{"type":"sendUnclear","outboxId":4,"subject":""}"#)?.subtitle == "")
    #expect(try write(#"{"type":"somethingOfTomorrow"}"#) == nil)
  }
}

@Suite struct Gone {
  let one = #"{"mail":812}"#
  let several = #"{"mail":null}"#

  func told(_ json: String) throws -> Told {
    try JSONDecoder().decode(Told.self, from: Data(json.utf8))
  }

  @Test func onlyWhatWasToldBefore() throws {
    let gone = try told(
      #"{"type":"gone","gone":["{\"mail\":812}","{\"mail\":null}"],"unread":3,"at":1000}"#)
    let all = [
      Shown(id: "a", about: one, at: 900),
      // Somebody wrote again since.
      Shown(id: "b", about: one, at: 1100),
      Shown(id: "c", about: #"{"mail":813}"#, at: 900),
      Shown(id: "d", about: several, at: 1000),
      Shown(id: "e", about: nil, at: 1),
    ]
    #expect(gone.old(among: all) == ["a", "d"])
    // Another one about the same is about to take its place.
    #expect(gone.old(among: all, besides: several) == ["a"])
    #expect(gone.isGone(several) && !gone.isGone(#"{"mail":813}"#) && !gone.isGone(nil))
    #expect(gone.unread == 3)
    #expect(!gone.write(on: UNMutableNotificationContent(), words: Words([:]), before: nil))
  }

  @Test func nothingWithoutAWord() throws {
    let letter = try told(#"{"type":"newMail","count":1,"threads":[{"from":"Maya"}],"at":1000}"#)
    #expect(letter.old(among: [Shown(id: "a", about: one, at: 1)]).isEmpty)
    let note = UNMutableNotificationContent()
    #expect(letter.write(on: note, words: Words([:]), before: nil))
    #expect(note.userInfo["at"] as? Double == 1000)
  }
}
