import Foundation

func testTrash(_ root: URL) throws {
    let fm = FileManager.default
    let home = root.physical
    let bin = home.appendingPathComponent(".Trash")
    try fm.createDirectory(at: bin, withIntermediateDirectories: false)
    func store() throws -> TrashStore {
        try TrashStore(home: home) { url in
            // Finder can give a trashed file a different name.
            let destination = bin.appendingPathComponent(UUID().uuidString)
            try fm.moveItem(at: url, to: destination)
            return destination
        }
    }
    func reject(_ action: () throws -> Void) {
        do {
            try action()
            preconditionFailure("Expected Springclean to refuse this operation")
        } catch { }
    }
    func candidate(_ url: URL) throws -> DiskItem {
        var item = try DiskItem(url: url)
        item.kind = .cache
        return item
    }

    let initial = try store()
    let file = home.appendingPathComponent("notes.txt")
    let data = Data("original".utf8)
    try data.write(to: file)
    var locked = try DiskItem(url: file)
    reject { try initial.move(locked) }
    locked.kind = .cache
    locked.issues = 1
    reject { try initial.move(locked) }
    try initial.move(candidate(file))
    precondition(!fm.fileExists(atPath: file.path))
    let reopened = try store()
    precondition(reopened.history.count == 1)
    let record = reopened.history[0]
    precondition(record.original.path == file.path && record.trashed != file)
    let replacement = Data("new".utf8)
    try replacement.write(to: file)
    reject { try reopened.restore(record) }
    let unchanged = try Data(contentsOf: file)
    precondition(unchanged == replacement && reopened.history.count == 1)
    try fm.moveItem(at: file, to: home.appendingPathComponent("other"))
    try reopened.restore(record)
    let restored = try Data(contentsOf: file)
    let saved = try store()
    precondition(restored == data && saved.history.isEmpty)
    reject { try saved.restore(record) }

    let active = try candidate(file)
    let handle = try FileHandle(forReadingFrom: file)
    let paths = try TrashStore.openPaths()
    try handle.close()
    precondition(paths.contains(file.path), "Failed to recognize open file")
    reject { try saved.move(active, openPaths: [file.path]) }
    let inside = home.appendingPathComponent("Build/inner")
    try fm.createDirectory(at: inside, withIntermediateDirectories: true)
    let deeplyNested = inside.appendingPathComponent("code.o")
    try data.write(to: deeplyNested)
    let measured = try Scanner().folder(home, kind: .build).items.first { $0.name == "Build" }!
    let unchangedTree = try Scanner().unchanged(measured)
    precondition(unchangedTree)
    try replacement.write(to: deeplyNested)
    reject { try saved.move(measured) }
    let stale = try candidate(file)
    try replacement.write(to: file, options: .atomic)
    reject { try saved.move(stale) }
    let link = home.appendingPathComponent("redirect")
    try fm.createSymbolicLink(at: link, withDestinationURL: home)
    let redirected = try candidate(link.appendingPathComponent("notes.txt"))
    reject { try saved.move(redirected) }
    precondition(fm.fileExists(atPath: file.path))

    var duplicate = try candidate(file)
    duplicate.kind = .copy
    reject { try saved.move(duplicate) }
    duplicate.keeper = file
    reject { try saved.move(duplicate) }
    let keeper = home.appendingPathComponent("keeper")
    duplicate.keeper = keeper
    reject { try saved.move(duplicate) }
    try Data("old".utf8).write(to: keeper)
    reject { try saved.move(duplicate) }
    try replacement.write(to: keeper, options: .atomic)
    try saved.move(duplicate)
    precondition(!fm.fileExists(atPath: file.path) && fm.fileExists(atPath: keeper.path))
    try saved.restore(saved.history[0])

    for path in ["Library/Application Support/local.springclean.mac", "Library/Application Support/Springclean", "Library/Application Support",
                 "Library/Keychains", ".config/test", ".rustup/toolchains/example",
                 ".cargo/credentials.toml", ".cargo/config.toml", ".ssh"] {
        let url = home.appendingPathComponent(path)
        try fm.createDirectory(at: url, withIntermediateDirectories: true)
        let item = try candidate(url)
        reject { try saved.move(item) }
        precondition(fm.fileExists(atPath: url.path))
    }
    for path in ["Library/Application Support/Test", "Library/Caches/example", "Library/Logs/app",
                 ".cache", ".cargo/registry", ".cargo/git", ".rustup/downloads", ".rustup/tmp",
                 "go/pkg/mod", "project/.claude/worktrees/test/target"] {
        let url = home.appendingPathComponent(path)
        try fm.createDirectory(at: url, withIntermediateDirectories: true)
        try saved.move(candidate(url))
        precondition(!fm.fileExists(atPath: url.path))
        try saved.restore(saved.history[0])
        precondition(fm.fileExists(atPath: url.path))
    }

    try saved.move(candidate(file))
    let edited = saved.history[0]
    try data.write(to: edited.trashed, options: .atomic)
    reject { try saved.restore(edited) }
    precondition(!fm.fileExists(atPath: file.path) && saved.history.count == 1)
}
