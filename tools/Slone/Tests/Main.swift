import AppKit

@main
struct Tests {
    @MainActor static func main() throws {
        setbuf(stdout, nil)
        let fm = FileManager.default
        let root = fm.temporaryDirectory.physical.appendingPathComponent(UUID().uuidString)
        try fm.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: root) }
        func folder(_ name: String) throws -> URL {
            let url = root.appendingPathComponent(name)
            try fm.createDirectory(at: url, withIntermediateDirectories: true)
            return url
        }
        try testTrash(folder("trash"))
        print("PASS Trash and restore")
        try testDuplicates(folder("copies"))
        print("PASS Duplicate files")
        try testScanner(folder("scan"))
        if #available(macOS 14.4, *), let output = ProcessInfo.processInfo.environment["SLONE_PREVIEWS"] {
            let sample = try folder("previews")
            let app = NSApplication.shared
            var failure: Error?
            Task { @MainActor in
                do { try await previews(URL(fileURLWithPath: output), root: sample) }
                catch { failure = error }
                app.stop(nil)
                app.postEvent(NSEvent.otherEvent(with: .applicationDefined, location: .zero, modifierFlags: [],
                    timestamp: 0, windowNumber: 0, context: nil, subtype: 0, data1: 0, data2: 0)!, atStart: true)
            }
            app.run()
            if let failure { throw failure }
        }
    }
}
