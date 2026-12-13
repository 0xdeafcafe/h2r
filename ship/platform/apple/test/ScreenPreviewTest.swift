// On macOS, from ship/platform/apple:
// swiftc ScreenPreview.swift test/ScreenPreviewTest.swift -o "$TMPDIR/preview-test"
// "$TMPDIR/preview-test"
import Darwin
import Foundation

@main
struct ScreenPreviewTest {
    static func main() throws {
        let files = FileManager.default
        let caches = files.temporaryDirectory.appending(path: UUID().uuidString)
        let folder = caches.appending(path: "H2Preview")
        try files.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? files.removeItem(at: caches) }
        let yaml = folder.appending(path: "screen.yaml")
        let ready = folder.appending(path: "ready")
        let request = Data("layout.main-menu\ntitle: Café\n".utf8)
        let empty = Data()
        let oneMiB = Data("a\n".utf8) + Data(repeating: 65, count: (1 << 20) - 2)
        precondition(ScreenPreview.parse(oneMiB) != nil)
        precondition(ScreenPreview.parse(oneMiB + Data([65])) == nil)
        for invalid in ["", "no-lf", "\ntitle", "name\n", ".a\ntitle", "a..b\ntitle",
                        "a/b\ntitle", "a\0b\ntitle", "a\nti\0tle", "a\r\ntitle",
                        String(repeating: "a", count: 129) + "\ntitle"] {
            precondition(ScreenPreview.parse(Data(invalid.utf8)) == nil)
        }
        precondition(ScreenPreview.parse(request + Data([255])) == nil)

        // Reject unsafe filesystem entries and consume invalid requests once.
        let dir = open(folder.path, O_RDONLY | O_DIRECTORY)
        precondition(dir >= 0)
        defer { close(dir) }
        let external = caches.appending(path: "outside")
        try request.write(to: external)
        try files.createSymbolicLink(at: yaml, withDestinationURL: external)
        try empty.write(to: ready)
        precondition(ScreenPreview.consume(dir) == nil)
        precondition(!files.fileExists(atPath: ready.path))
        precondition(files.fileExists(atPath: external.path))
        try request.write(to: yaml)
        try files.createSymbolicLink(at: ready, withDestinationURL: external)
        precondition(ScreenPreview.consume(dir) == nil)
        precondition(!files.fileExists(atPath: ready.path))
        try request.write(to: yaml)
        try request.write(to: ready)
        precondition(ScreenPreview.consume(dir) == nil)
        precondition(!files.fileExists(atPath: ready.path))

        // Exercise the real filesystem source, including a request queued
        // before launch, a partial copy, then two complete requests.
        try Data("old\nold".utf8).write(to: yaml)
        try empty.write(to: ready)
        let signal = DispatchSemaphore(value: 0)
        var listener: ScreenPreview? = ScreenPreview(caches: caches.path) { name, body in
            precondition(!Thread.isMainThread)
            precondition(name == "layout.main-menu" && body == "title: Café\n")
            signal.signal()
        }
        precondition(listener != nil)
        precondition(!files.fileExists(atPath: ready.path))
        for _ in 0..<2 {
            try request.write(to: yaml)
            precondition(signal.wait(timeout: .now() + 0.1) == .timedOut)
            try empty.write(to: ready)
            precondition(signal.wait(timeout: .now() + 3) == .success)
            precondition(!files.fileExists(atPath: ready.path))
            precondition(!files.fileExists(atPath: yaml.path))
        }
        listener = nil
        try request.write(to: yaml)
        try empty.write(to: ready)
        precondition(signal.wait(timeout: .now() + 0.1) == .timedOut)
        try files.removeItem(at: folder)
        try files.createSymbolicLink(at: folder, withDestinationURL: caches)
        precondition(ScreenPreview(caches: caches.path) { _, _ in } == nil)
        print("ScreenPreview passed")
    }
}
