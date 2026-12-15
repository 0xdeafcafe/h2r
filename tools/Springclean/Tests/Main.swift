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
        try checkLayouts(root: folder("layouts"))
    }
}
