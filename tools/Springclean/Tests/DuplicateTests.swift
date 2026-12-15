import Foundation

func testDuplicates(_ root: URL) throws {
    let fm = FileManager.default
    let dir = root.physical
    func write(_ name: String, _ bytes: Data) throws -> DiskItem {
        let url = dir.appendingPathComponent(name)
        try bytes.write(to: url, options: .withoutOverwriting)
        return try DiskItem(url: url)
    }

    var bytes = Data(repeating: 3, count: 2 * 1024 * 1024 + 19)
    let first = try write("a", bytes)
    let second = try write("b", bytes)
    bytes[bytes.count - 1] = 4
    let differentTail = try write("c", bytes)
    let tiny = Data("hello".utf8)
    let original = try write("d", tiny)
    let copy = try write("e", tiny)
    let stale = try write("replaced", tiny)
    try tiny.write(to: stale.url, options: .atomic)

    let linked = try write("linked", tiny)
    let alias = dir.appendingPathComponent("hard-link")
    try fm.linkItem(at: linked.url, to: alias)
    let missing = try write("missing", tiny)
    try fm.removeItem(at: missing.url)
    let link = try write("symlink", tiny)
    try fm.moveItem(at: link.url, to: dir.appendingPathComponent("target"))
    try fm.createSymbolicLink(atPath: link.url.path, withDestinationPath: "target")

    let files = try [
        second, first, differentTail, original, original, copy, stale, missing, link,
        DiskItem(url: linked.url), DiskItem(url: alias), write("empty-a", Data()), write("empty-b", Data())
    ]
    var progress = 0
    var total = 0
    let groups = try Duplicates.find(files) { current, count in
        precondition(current >= progress && current <= count)
        progress = current
        total = count
    }
    precondition(progress == total && total > 0)
    precondition(groups.map { $0.map { $0.url.lastPathComponent } } == [["a", "b"], ["d", "e"]])

    let matching = try Duplicates.equal(first, second)
    let mismatch = try Duplicates.equal(first, differentTail)
    let identicalPath = try Duplicates.equal(first, first)
    let redirected = try Duplicates.equal(original, link)
    try tiny.write(to: copy.url, options: .atomic)
    let replaced = try Duplicates.equal(original, copy)
    precondition(matching && !mismatch && !identicalPath && !redirected && !replaced)
}
