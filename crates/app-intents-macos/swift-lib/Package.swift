// swift-tools-version:5.9

import PackageDescription

// The metadata macOS reads the actions from names them by this module, so the target keeps the
// name metadata.sh compiles it under.
let package = Package(
  name: "app-intents-swift",
  platforms: [.macOS("15.0")],
  products: [
    .library(name: "app-intents-swift", type: .static, targets: ["LibrelogIntents"])
  ],
  targets: [
    .target(name: "LibrelogIntents", path: "src")
  ]
)
