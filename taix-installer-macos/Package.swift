// swift-tools-version:5.9
import PackageDescription

let package = Package(
    name: "TaixSetup",
    platforms: [.macOS(.v12)],
    products: [
        .executable(name: "TaixSetup", targets: ["TaixSetup"]),
    ],
    targets: [
        .executableTarget(
            name: "TaixSetup",
            path: "Sources/TaixSetup"
        ),
    ]
)
