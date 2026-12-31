// swift-tools-version:6.2
import PackageDescription

// What Envelope shares with its part that shows notifications of the server
// (Service/), which iOS runs without it. `swift test` here tries it on a Mac.
let package = Package(
  name: "Told",
  platforms: [.iOS(.v18), .macOS(.v15)],
  products: [
    .library(name: "Told", targets: ["Told"])
  ],
  targets: [
    .target(name: "Told", path: "Sources"),
    .testTarget(name: "ToldTests", dependencies: ["Told"], path: "Tests"),
  ]
)
