import Foundation
import Darwin

struct ScanStatus: Sendable {
    let path: String
    let files: Int
    let bytes: Int64
}

private struct Identity: Hashable {
    let device: Int32
    let inode: UInt64
}

final class Scanner {
    private let progress: (ScanStatus) -> Void
    private var seen = Set<Identity>()
    private var scan = Scan()
    private var total: Int64 = 0
    private var lastUpdate = Date.distantPast
    private let fm = FileManager.default
    private var visited = Set<String>()
    private var measured = Set<Identity>()

    init(progress: @escaping (ScanStatus) -> Void = { _ in }) {
        self.progress = progress
    }

    private func tick(_ path: String) throws {
        try Task.checkCancellation()
        if Date().timeIntervalSince(lastUpdate) > 0.12 {
            lastUpdate = Date()
            progress(ScanStatus(path: path, files: scan.files, bytes: total))
        }
    }

    // Reading only metadata here keeps the main scan independent of file contents.
    private func walk(_ url: URL, namesOnly: Bool = false,
                      visit: (UnsafeMutablePointer<FTSENT>) throws -> Bool) throws {
        guard let tree = slone_open(url.path, namesOnly ? 1 : 0) else { scan.issues += 1; return }
        defer { fts_close(tree) }
        var entries = 0
        while true {
            errno = 0
            guard let node = fts_read(tree) else {
                if errno != 0 { scan.issues += 1 }
                break
            }
            entries += 1
            if entries % 2048 == 0 { try tick(url.path) }
            switch Int32(node.pointee.fts_info) {
            case FTS_DNR, FTS_ERR, FTS_NS, FTS_DC: scan.issues += 1
            case FTS_D, FTS_F, FTS_SL, FTS_SLNONE:
                if namesOnly && node.pointee.fts_info != FTS_D { continue }
                if try !visit(node) { fts_set(tree, node, FTS_SKIP) }
            default: break
            }
        }
    }

    private func measure(_ url: URL, _ area: Area, _ kind: Kind, _ label: String? = nil) throws {
        try tick(url.path)
        guard visited.insert(url.path).inserted, var item = try? DiskItem(url: url),
              item.stamp.isDirectory || item.stamp.isFile else { return }
        if item.stamp.isDirectory && !measured.insert(Identity(device: item.stamp.device, inode: item.stamp.inode)).inserted {
            return
        }
        item.kind = kind
        item.area = area
        item.label = label
        let before = scan.issues
        try walk(url) { node in
            let info = node.pointee.fts_statp.pointee
            if node.pointee.fts_level > 0, info.st_mode & S_IFMT == S_IFDIR,
               measured.contains(Identity(device: info.st_dev, inode: info.st_ino)) {
                // Another configured root already accounts for this subtree.
                item.kind = .locked
                return false
            }
            // Directory mtimes alone miss writes deep inside a build or app database.
            if node.pointee.fts_level > 0 {
                var fingerprint = Hasher()
                fingerprint.combine(info.st_ino)
                fingerprint.combine(info.st_size)
                fingerprint.combine(info.st_mtimespec.tv_sec)
                fingerprint.combine(info.st_mtimespec.tv_nsec)
                fingerprint.combine(info.st_ctimespec.tv_sec)
                fingerprint.combine(info.st_ctimespec.tv_nsec)
                item.treeSignature &+= UInt64(truncatingIfNeeded: fingerprint.finalize())
            }
            item.latest = max(item.latest, info.st_mtimespec.tv_sec)
            if info.st_mode & S_IFMT == S_IFREG {
                item.count += 1
                scan.files += 1
                let size = info.st_blocks * 512
                if info.st_nlink > 1 {
                    item.shared += size
                    if !seen.insert(Identity(device: info.st_dev, inode: info.st_ino)).inserted { return true }
                }
                item.bytes += size
                total += size
            }
            return true
        }
        item.issues = scan.issues - before
        if item.issues > 0 { item.kind = .locked }
        scan.items.append(item)
    }

    func unchanged(_ item: DiskItem) throws -> Bool {
        try measure(item.url, item.area, item.kind)
        guard let current = scan.items.first else { return false }
        return current.issues == 0 && current.stamp == item.stamp &&
            current.count == item.count && current.treeSignature == item.treeSignature
    }

    private func children(_ url: URL) -> [URL] {
        do {
            return try fm.contentsOfDirectory(at: url, includingPropertiesForKeys: nil)
                .filter { $0.lastPathComponent != ".DS_Store" }
                .sorted { $0.path < $1.path }
        } catch CocoaError.fileReadNoSuchFile { return [] }
        catch { scan.issues += 1; return [] }
    }

    func folder(_ url: URL, kind: Kind = .locked) throws -> Scan {
        for child in children(url) {
            let cache = ["cache", "caches", "code cache", "gpucache", "cacheddata", "dawncache",
                         "cachedextensions", "cachedvsixs"].contains(child.lastPathComponent.lowercased())
            let appData = url.path.contains("/Library/Application Support/")
            try measure(child, .folder, cache && appData ? .cache : kind)
        }
        scan.finish()
        return scan
    }

    func duplicates(_ folder: URL) throws -> Scan {
        var files: [DiskItem] = []
        try walk(folder) { node in
            let info = node.pointee.fts_statp.pointee
            if info.st_mode & S_IFMT == S_IFLNK { return true }
            if info.st_mode & S_IFMT == S_IFDIR {
                let name = String(cString: slone_name(node))
                return !name.hasPrefix(".") && !["app", "photoslibrary", "bundle"].contains((name as NSString).pathExtension.lowercased())
            }
            scan.files += 1
            if info.st_size >= 1_000_000, info.st_nlink == 1, info.st_flags & UInt32(SF_DATALESS) == 0,
               let path = String(validatingUTF8: node.pointee.fts_path),
               var file = try? DiskItem(url: URL(fileURLWithPath: path)) {
                file.bytes = info.st_blocks * 512
                files.append(file)
            }
            return true
        }
        let groups = try Duplicates.find(files) { current, count in
            if Date().timeIntervalSince(lastUpdate) > 0.1 {
                lastUpdate = Date()
                progress(ScanStatus(path: "Comparing \(current) of \(count) files", files: scan.files, bytes: 0))
            }
        }
        for group in groups {
            for (index, var file) in group.enumerated() {
                file.keeper = group[0].url
                if index > 0 { file.kind = .copy }
                scan.items.append(file)
            }
        }
        scan.date = Date()
        return scan
    }

    private func projects(_ root: URL) throws {
        try tick(root.path)
        try walk(root, namesOnly: true) { node in
            guard node.pointee.fts_level > 0 else { return true }
            let name = String(cString: slone_name(node))
            switch name {
            case ".cargo":
                let url = URL(fileURLWithPath: String(cString: node.pointee.fts_path), isDirectory: true)
                if let target = Catalog.cargoTarget(url) {
                    try measure(target, .rust, .build, url.deletingLastPathComponent().lastPathComponent + " · " + target.lastPathComponent)
                }
                return false
            case ".git", ".svn", ".hg", ".Trash", ".idea", "vendor", ".venv": return false
            case "target", "node_modules", ".build", ".next", ".turbo", ".gradle",
                 ".parcel-cache", "dist", "build", "worktrees", "go-build":
                let url = URL(fileURLWithPath: String(cString: node.pointee.fts_path), isDirectory: true)
                let parent = url.deletingLastPathComponent()
                if name == "worktrees" && [".claude", ".codex", ".cursor"].contains(parent.lastPathComponent) {
                    for tree in children(url) { try measure(tree, .projects, .locked, "Worktree · " + tree.lastPathComponent) }
                } else if name == "target" {
                    guard fm.fileExists(atPath: parent.appendingPathComponent("Cargo.toml").path) ||
                          fm.fileExists(atPath: url.appendingPathComponent(".rustc_info.json").path) else { return true }
                    try measure(url, .rust, .build, parent.lastPathComponent + " · target")
                } else if name == "worktrees" { return true }
                else {
                    let kind: Kind = ["dist", "build", ".gradle"].contains(name) ? .locked : .build
                    try measure(url, name == "go-build" ? .go : .projects, kind, parent.lastPathComponent + " · " + name)
                }
                return false
            default: return true
            }
        }
    }

    func overview(home: URL = FileManager.default.homeDirectoryForCurrentUser,
                  builds: URL = URL(fileURLWithPath: "/Volumes/Builds"),
                  temp: URL = FileManager.default.temporaryDirectory,
                  environment env: [String: String] = ProcessInfo.processInfo.environment,
                  extra: [URL] = []) throws -> Scan {
        let catalog = Catalog(home: home, builds: builds, temp: temp, env: env)
        for location in catalog.locations() {
            try tick(location.url.path)
            guard (try? FileStamp.read(location.url)) != nil else { continue }
            if location.split {
                for child in children(location.url) {
                    if let entry = catalog.classify(child, in: location) {
                        try measure(child, entry.area, entry.kind, entry.label)
                    }
                }
            } else {
                try measure(location.url, location.area, location.kind, location.label)
            }
        }
        for project in children(builds.appendingPathComponent("targets")) where
            (try? FileStamp.read(project).isDirectory) == true {
            for target in children(project) {
                let known = [".rustc_info.json", "CACHEDIR.TAG"].contains {
                    fm.fileExists(atPath: target.appendingPathComponent($0).path)
                }
                try measure(target, .rust, known ? .build : .locked, project.lastPathComponent + " · " + target.lastPathComponent)
            }
        }
        let roots = ["Source", "Sources", "Projects", "Developer", "Code", "Workspace", "Workspaces",
                     "Repos", "src", "dev", "go/src", "Documents/GitHub"].map { home.appendingPathComponent($0) } + extra
        var rootIDs = Set<Identity>()
        for root in roots {
            guard let stamp = try? FileStamp.read(root), stamp.isDirectory,
                  rootIDs.insert(Identity(device: stamp.device, inode: stamp.inode)).inserted else { continue }
            try projects(root)
        }
        scan.finish()
        return scan
    }
}
