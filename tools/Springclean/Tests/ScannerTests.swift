import Foundation
import Darwin

func testScanner(_ root: URL) throws {
    let fm = FileManager.default
    let home = root.appendingPathComponent("home")
    let builds = root.appendingPathComponent("builds")
    var allocated: Int64 = 0
    func write(_ base: URL, _ path: String, _ text: String? = nil) throws -> URL {
        let file = base.appendingPathComponent(path)
        try fm.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try (text.map { Data($0.utf8) } ?? Data(repeating: 1, count: 4096)).write(to: file)
        var metadata = stat()
        precondition(lstat(file.path, &metadata) == 0)
        allocated += metadata.st_blocks * 512
        return file
    }
    let examples: [(String, Area, Kind)] = [
        ("Library/Caches/Browser", .caches, .cache),
        ("Library/Application Support/Browser", .support, .locked),
        ("Library/Application Support/Adobe", .support, .locked),
        ("Library/Caches/go-build", .caches, .cache),
        ("go/pkg/mod", .caches, .cache),
        (".cargo/registry/cache", .caches, .cache),
        (".rustup/toolchains/stable", .hidden, .locked),
        (".config/rush/keep", .hidden, .locked),
        (".claude/projects", .hidden, .locked),
        (".codex/cache", .caches, .cache),
        (".config/editor", .hidden, .locked),
        ("Source/client/node_modules", .projects, .build),
        ("Source/client/.claude/worktrees/lane", .projects, .locked),
        ("Source/client/target", .projects, .build)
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
    let unknown = try write(home, ".tool/cache/state")
    let history = try write(home, "Library/Application Support/Google/Chrome/Default/History")
    let trashed = try write(home, ".Trash/Discarded/file")
    let temporary = try write(tmp, "arbitrary/data")
    let crowded = home.appendingPathComponent("Pictures/Albums/Trip")
    for i in 0..<1001 { _ = try write(crowded, "image-\(i)") }
    _ = try write(home, "Pictures/Albums/Other/photo")
    let scan = try Scanner().overview(home: home, builds: builds, temp: tmp, environment: [:])
    for (name, area, kind) in examples {
        let item = scan.items.first { $0.id == home.appendingPathComponent(name).path }
        precondition(item?.area == area && item?.kind == kind && item?.bytes ?? 0 > 0, "Classification failed: " + name)
    }
    func checkProtected(_ file: URL, in areas: [Area]) {
        let row = scan.items.filter { file.path == $0.id || file.path.hasPrefix($0.id + "/") }
            .max { $0.id.count < $1.id.count }
        guard let row else { preconditionFailure("Missing scan entry for " + file.path) }
        precondition(areas.contains(row.area) && row.kind == .locked && !row.selectable,
                     "Unprotected scan entry for " + file.path)
    }
    checkProtected(unknown, in: [.hidden, .caches])
    checkProtected(history, in: [.support])
    checkProtected(trashed, in: [.trash])
    checkProtected(temporary, in: [.temporary])
    let match = scan.items.compactMap(\.crowded).first { $0.url.path == crowded.path }
    precondition(match?.count == 1001, "Crowded folders must report direct files only")
    precondition(scan.items.first { $0.id.hasSuffix("config.toml") }?.kind == .locked)
    let custom = scan.items.first { $0.id.hasSuffix("custom-target") }
    precondition(custom?.area == .projects && custom?.kind == .build)
    precondition(!scan.items.contains { $0.id.hasSuffix("another/target") })
    let linked = scan.items.filter { $0.shared > 0 }
    precondition(linked.count == 2 && linked[0].bytes > 0 && linked[1].bytes == 0)
    // Both configured Go paths and Library/Caches can discover go-build.
    let goBuild = home.appendingPathComponent("Library/Caches/go-build").path
    precondition(scan.items.filter { $0.id == goBuild }.count == 1)
    precondition(scan.bytes <= allocated, "Counted more blocks than the fixture owns")
    print("PASS Protected data, crowded folder detection and allocated size accounting")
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
    precondition(next.items.contains { $0.id.hasSuffix("custom/go-build") && $0.area == .caches && $0.kind == .cache })
    print("PASS \(examples.count) locations, settings, Go overrides, hard links and cycles")

    // Change the data alone to recognize a new application and lower the evidence
    // threshold so these checks need only small disposable files.
    let config = try Data(contentsOf: Bundle.main.url(forResource: "Rules", withExtension: "json")!)
    var json = try JSONSerialization.jsonObject(with: config) as! [String: Any]
    var limits = json["thresholds"] as! [String: Int]
    limits["staleBytes"] = 1
    json["thresholds"] = limits
    var matches = json["matches"] as! [[String: Any]]
    matches.insert(["names": ["*NewEditor*"], "label": "Photo library", "protect": true], at: 0)
    json["matches"] = matches
    let customRules = try JSONDecoder().decode(Rules.self, from: JSONSerialization.data(withJSONObject: json))
    _ = try write(home, "Library/Caches/NewEditor/archive")
    let result = try Scanner().overview(home: home, builds: builds, temp: tmp, environment: [:], rules: customRules)
    let protected = result.items.first { $0.id.hasSuffix("/NewEditor") }
    precondition(protected?.kind == .locked && protected?.name.contains("Photo library") == true)
    precondition(result.items.contains { $0.signal?.url.path == history.path && $0.kind == .locked })
    precondition(result.items.contains { $0.signal?.url.path == unknown.deletingLastPathComponent().path && $0.kind == .locked })
    var old = try DiskItem(url: unknown)
    old.kind = .cache
    old.bytes = 200_000_000
    old.assess(customRules.thresholds, now: old.date.addingTimeInterval(31 * 86400))
    precondition(old.finding?.contains("30 days") == true)
    print("PASS Custom rules, profile and cache signals, and age thresholds")
}
