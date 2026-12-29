// swift-tools-version: 6.0
import PackageDescription

// The Rust side (crates/bridge) is linked as a static library. Its Swift
// bindings and C header are generated into Generated/ and the library's
// directory is passed in AN_RUST_LIB_DIR: always build through
// scripts/build-app.sh (`make build`, `make dev`), not `swift build` directly.
let rustLibDir = Context.environment["AN_RUST_LIB_DIR"] ?? "../target/debug"

let package = Package(
    name: "AudioNotes",
    platforms: [.macOS("14.2")],
    products: [.executable(name: "audio-notes", targets: ["AudioNotes"])],
    targets: [
        .systemLibrary(name: "AudioNotesCoreFFI", path: "Generated/AudioNotesCoreFFI"),
        .target(
            name: "AudioNotesCore",
            dependencies: ["AudioNotesCoreFFI"],
            path: "Generated/AudioNotesCore",
            linkerSettings: [
                .unsafeFlags(["-L", rustLibDir]),
                .linkedLibrary("an_bridge"),
                .linkedLibrary("iconv"),
                .linkedFramework("AudioToolbox"),
                .linkedFramework("CoreAudio"),
                .linkedFramework("CoreServices"),
                .linkedFramework("IOKit"),
                .linkedFramework("Security"),
                .linkedFramework("SystemConfiguration"),
            ]
        ),
        .executableTarget(name: "AudioNotes", dependencies: ["AudioNotesCore"]),
    ],
    swiftLanguageModes: [.v6]
)
