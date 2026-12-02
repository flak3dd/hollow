// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "HollowApp",
    platforms: [
        .macOS(.v14)
    ],
    products: [
        .executable(
            name: "HollowApp",
            targets: ["HollowApp"]
        )
    ],
    dependencies: [
        .package(path: "../../packages/HollowKit")
    ],
    targets: [
        .executableTarget(
            name: "HollowApp",
            dependencies: [
                .product(name: "HollowKit", package: "HollowKit")
            ],
            path: "Sources/HollowApp",
            swiftSettings: [
                .swiftLanguageMode(.v6)
            ]
        ),
        .testTarget(
            name: "HollowAppTests",
            dependencies: ["HollowApp"],
            path: "Tests/HollowAppTests",
            swiftSettings: [
                .swiftLanguageMode(.v6)
            ]
        )
    ]
)
