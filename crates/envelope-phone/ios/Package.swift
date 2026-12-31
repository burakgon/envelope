// swift-tools-version:6.2
import PackageDescription

let package = Package(
  name: "envelope-phone",
  platforms: [.iOS(.v18)],
  products: [
    .library(name: "envelope-phone", type: .static, targets: ["envelope-phone"])
  ],
  dependencies: [
    .package(name: "Tauri", path: "../.tauri/tauri-api")
  ],
  targets: [
    .target(
      name: "envelope-phone",
      dependencies: [.byName(name: "Tauri")],
      path: "Sources")
  ]
)
