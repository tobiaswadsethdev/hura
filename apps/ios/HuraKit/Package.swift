// swift-tools-version:6.0

import PackageDescription

let package = Package(
    name: "HuraKit",
    platforms: [.iOS(.v17), .macOS(.v14)],
    products: [
        .library(name: "HuraKit", targets: ["HuraKit"]),
    ],
    targets: [
        // highlight.js, for colouring code: its script and its licence.
        .target(name: "HuraKit", resources: [
            .copy("Syntax/highlight.min.js"),
            .copy("Syntax/highlight.js-LICENSE.md"),
            .copy("Syntax/highlight.js-NOTICE.txt"),
        ]),
        .testTarget(name: "HuraKitTests", dependencies: ["HuraKit"]),
    ]
)
