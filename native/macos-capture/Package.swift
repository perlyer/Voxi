// swift-tools-version: 6.2

import PackageDescription

let package = Package(
    name: "VoxiCapture",
    platforms: [
        .macOS(.v15),
    ],
    products: [
        .library(name: "VoxiCapture", type: .static, targets: ["VoxiCapture"]),
        .library(name: "VoxiCaptureProbe", targets: ["VoxiCaptureProbe"]),
        .executable(name: "voxi-capture-probe", targets: ["voxi-capture-probe"]),
    ],
    targets: [
        .target(name: "VoxiCapture"),
        .target(name: "VoxiCaptureProbe"),
        .executableTarget(
            name: "voxi-capture-probe",
            dependencies: ["VoxiCaptureProbe"]
        ),
        .testTarget(
            name: "VoxiCaptureTests",
            dependencies: ["VoxiCapture"]
        ),
        .testTarget(
            name: "VoxiCaptureProbeTests",
            dependencies: ["VoxiCaptureProbe"]
        ),
    ],
    swiftLanguageModes: [.v5]
)
