// swift-tools-version:5.9
import PackageDescription

// zenDraw: Schlanke Bildschirm-Annotations-App für macOS.
let package = Package(
    name: "zenDraw",
    platforms: [.macOS(.v13)],
    targets: [
        .executableTarget(
            name: "zenDraw",
            path: "Sources/zenDraw"
        )
    ]
)
