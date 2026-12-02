// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "HollowKit",
    platforms: [
        .macOS(.v14),
        .iOS(.v17)
    ],
    products: [
        .library(
            name: "HollowKit",
            targets: ["HollowKit"]
        )
    ],
    targets: [
        .target(
            name: "HollowKit",
            path: "Sources/HollowKit",
            swiftSettings: [
                .swiftLanguageMode(.v6)
            ]
        ),
        .testTarget(
            name: "HollowKitTests",
            dependencies: ["HollowKit"],
            path: "Tests/HollowKitTests",
            swiftSettings: [
                .swiftLanguageMode(.v6)
            ]
        )
    ]
)
