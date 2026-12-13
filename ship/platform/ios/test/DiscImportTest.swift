// On macOS, from ship/platform/ios:
// swiftc H2iOS/DiscImport.swift test/DiscImportTest.swift -o "$TMPDIR/disc-import-test"
// "$TMPDIR/disc-import-test"
import Foundation

@main
struct DiscImportTest {
    static func main() throws {
        let files = FileManager.default
        let root = files.temporaryDirectory.appending(path: UUID().uuidString)
        try files.createDirectory(at: root, withIntermediateDirectories: false)
        defer { try? files.removeItem(at: root) }

        let disc = DiscImport(games: root.appending(path: "Games"))
        let incoming = disc.games.appending(path: "Incoming")
        let target = incoming.appending(path: "halo2.iso")
        let ready = incoming.appending(path: "ready")
        let installed = disc.games.appending(path: "halo2.iso")
        let source = root.appending(path: "My disc.ISO")
        let abc = Data("abc".utf8)
        try abc.write(to: source)
        precondition(!disc.hasDisc)
        try disc.stage(source)
        precondition(disc.hasDisc)
        try check(target, abc)
        try check(ready, Data("3".utf8))
        precondition(!files.fileExists(atPath: installed.path))

        // Existing image and previous handoff survive rejected selections.
        try abc.write(to: installed)
        try Data().write(to: source)
        try reject(disc, source)
        try reject(disc, root.appending(path: "hello.txt"))
        try check(target, abc)
        try check(ready, Data("3".utf8))

        let next = Data("next".utf8)
        try next.write(to: source)
        try disc.stage(source)
        try check(target, next)
        try check(ready, Data("4".utf8))
        try check(installed, abc)
        try check(source, next)

        let other = root.appending(path: "Other")
        try files.createDirectory(at: other, withIntermediateDirectories: false)
        try files.removeItem(at: incoming)
        try files.createSymbolicLink(at: incoming, withDestinationURL: other)
        try reject(disc, source)
        let contents = try files.contentsOfDirectory(atPath: other.path)
        precondition(contents.isEmpty)
        try check(installed, abc)
        print("DiscImport passed")
    }

    static func check(_ url: URL, _ expected: Data) throws {
        let actual = try Data(contentsOf: url)
        precondition(actual == expected, url.path)
    }

    static func reject(_ disc: DiscImport, _ source: URL) throws {
        do {
            try disc.stage(source)
            fatalError("Unexpectedly staged " + source.path)
        } catch is DiscImport.ImportError {}
    }
}
