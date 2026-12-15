import Foundation

func testScanner(_ root: URL) throws {
    let fm = FileManager.default
    let home = root.appendingPathComponent("home")
    let builds = root.appendingPathComponent("builds")
    func write(_ base: URL, _ path: String, _ text: String? = nil) throws -> URL {
        let file = base.appendingPathComponent(path)
        try fm.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try (text.map { Data($0.utf8) } ?? Data(repeating: 1, count: 4096)).write(to: file)
        return file
    }
    let examples: [(String, Area, Kind)] = [
        ("Library/Caches/Browser", .caches, .cache),
        ("Library/Application Support/Browser", .support, .support),
        ("Library/Caches/go-build", .go, .cache),
        ("go/pkg/mod", .go, .cache),
        (".cargo/registry/cache", .rust, .cache),
        (".rustup/toolchains/stable", .rust, .locked),
        (".config/rush/keep", .rush, .locked),
        (".claude/projects", .ai, .locked),
        (".codex/cache", .ai, .cache),
        (".config/editor", .hidden, .locked),
        ("Source/client/node_modules", .projects, .build),
        ("Source/client/.claude/worktrees/lane", .projects, .locked),
        ("Source/client/target", .rust, .build)
    ]
    for (name, _, _) in examples { _ = try write(home, name + "/example") }
    _ = try write(home, "Source/client/Cargo.toml")
    _ = try write(home, "Source/client/.cargo/config.toml", "[build]\ntarget-dir = \"custom-target\"\n")
    _ = try write(home, "Source/client/custom-target/.rustc_info.json")
    _ = try write(home, ".cargo/config.toml")
    _ = try write(home, "Source/client/src/main.rs")
    _ = try write(home, "Source/another/target/plain")
    let artifact = try write(builds, "targets/app/testing/shared")
    try fm.createDirectory(at: builds.appendingPathComponent("kache"), withIntermediateDirectories: true)
    try fm.linkItem(at: artifact, to: builds.appendingPathComponent("kache/shared"))
    try fm.createSymbolicLink(at: home.appendingPathComponent("Source/client/target/loop"), withDestinationURL: home)
    try fm.createSymbolicLink(at: home.appendingPathComponent("Source/client/alias"), withDestinationURL: builds)
    let tmp = root.appendingPathComponent("tmp")
    let scan = try Scanner().overview(home: home, builds: builds, temp: tmp, environment: [:])
    for (name, area, kind) in examples {
        let item = scan.items.first { $0.id == home.appendingPathComponent(name).path }
        precondition(item?.area == area && item?.kind == kind && item?.bytes ?? 0 > 0, "Classification failed: " + name)
    }
    precondition(scan.items.first { $0.id.hasSuffix("config.toml") }?.kind == .locked)
    precondition(scan.items.first { $0.id.hasSuffix("custom-target") }?.area == .rust)
    precondition(!scan.items.contains { $0.id.hasSuffix("another/target") })
    let linked = scan.items.filter { $0.shared > 0 }
    precondition(linked.count == 2 && linked[0].bytes > 0 && linked[1].bytes == 0)
    precondition(scan.issues == 0, "Unexpected scan failures: \(scan.issues)")
    var changed = scan
    let target = scan.items.first { $0.id.hasSuffix("client/target") }!
    changed.remove([target])
    precondition(changed.bytes == scan.bytes - target.bytes && changed.items.count == scan.items.count - 1)
    let nested = try Scanner().folder(home.appendingPathComponent("Library/Caches/Browser"))
    changed.remove(nested.items)
    let browser = changed.items.first { $0.id.hasSuffix("Caches/Browser") }
    precondition(browser?.bytes == 0 && browser?.kind == .locked)
    print("PASS Cleanup updates the report and locks changed parents")
    _ = try write(home, "Library/Application Support/go/env", "GOCACHE=" + root.path + "/custom/go-build\n")
    _ = try write(root, "custom/go-build/data")
    let next = try Scanner().overview(home: home, builds: builds, temp: tmp, environment: [:])
    precondition(next.items.contains { $0.id.hasSuffix("custom/go-build") && $0.area == .go })
    print("PASS \(examples.count) locations, settings, Go overrides, hard links and cycles")
}
