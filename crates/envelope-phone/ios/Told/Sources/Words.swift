import Foundation

/// The words of notifications in the language of the interface, as the shell
/// has them (strings.rs). What is not there is in English.
public struct Words: Sendable {
  private let all: [String: String]

  public init(_ all: [String: String]) {
    self.all = all
  }

  /// Those of the last time that Envelope ran.
  public static func kept() -> Words {
    Words(Kept.words.read() ?? [:])
  }

  public func say(
    _ key: String, _ english: String, with: KeyValuePairs<String, Int> = [:]
  ) -> String {
    let text = all["native.\(key)"].flatMap { $0.isEmpty ? nil : $0 } ?? english
    return with.reduce(text) { $0.replacing("{\($1.key)}", with: "\($1.value)") }
  }
}
