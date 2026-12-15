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
    private var thresholds: Rules.Thresholds?
    private var signals: Rules.Signals?
    private var covered = Set<String>()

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
        guard let tree = springclean_open(url.path, namesOnly ? 1 : 0) else { scan.issues += 1; return }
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
                if !namesOnly {
                    if node.pointee.fts_info == FTS_D { node.pointee.fts_number = 0 }
                    if node.pointee.fts_level > 0 { node.pointee.fts_parent.pointee.fts_number += 1 }
                }
                if namesOnly && node.pointee.fts_info != FTS_D { continue }
                if try !visit(node) { fts_set(tree, node, FTS_SKIP) }
            case FTS_DP where !namesOnly: _ = try visit(node)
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
        if item.stamp.isDirectory { covered.insert(url.path) }
        item.kind = kind
        item.area = area
        item.label = label
        let before = scan.issues
        // Track the largest recognizable nested store without opening its contents.
        let hints = [.support, .library, .hidden, .personal].contains(area) ? signals : nil
        var starts: [Int: (String, Int64)] = [:]
        func record(_ node: UnsafeMutablePointer<FTSENT>, _ label: String, _ bytes: Int64) {
            guard let thresholds, bytes >= thresholds.staleBytes, bytes > (item.signal?.bytes ?? 0),
                  let path = String(validatingUTF8: node.pointee.fts_path) else { return }
            item.signal = (URL(fileURLWithPath: path), label, bytes)
        }
        try walk(url) { node in
            if node.pointee.fts_info == FTS_DP {
                let count = Int(node.pointee.fts_number)
                if !starts.isEmpty, let (label, start) = starts.removeValue(forKey: Int(node.pointee.fts_level)) {
                    record(node, label, item.bytes - start)
                }
                if let thresholds, count >= thresholds.entries, count > (item.crowded?.count ?? 0),
                   let path = String(validatingUTF8: node.pointee.fts_path) {
                    item.crowded = (URL(fileURLWithPath: path, isDirectory: true), count)
                }
                return true
            }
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
            if let hints, info.st_mode & S_IFMT == S_IFDIR,
               let label = hints.directories[String(cString: springclean_name(node)).lowercased()] {
                starts[Int(node.pointee.fts_level)] = (label, item.bytes)
            }
            if info.st_mode & S_IFMT == S_IFREG {
                item.count += 1
                scan.files += 1
                let size = info.st_blocks * 512
                if info.st_nlink > 1 {
                    item.shared += size
                    if !seen.insert(Identity(device: info.st_dev, inode: info.st_ino)).inserted { return true }
                }
                item.bytes += size
                if let hints, size >= (thresholds?.staleBytes ?? .max),
                   let label = hints.files[String(cString: springclean_name(node))] {
                    record(node, label, size)
                }
                total += size
            }
            return true
        }
        item.issues = scan.issues - before
        if item.issues > 0 { item.kind = .locked }
        if let thresholds { item.assess(thresholds) }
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
        thresholds = try Rules.bundled.get().thresholds
        for child in children(url) { try measure(child, .folder, kind) }
        scan.finish()
        return scan
    }

    func duplicates(_ folder: URL) throws -> Scan {
        var files: [DiskItem] = []
        try walk(folder) { node in
            if node.pointee.fts_info == FTS_DP { return true }
            let info = node.pointee.fts_statp.pointee
            if info.st_mode & S_IFMT == S_IFLNK { return true }
            if info.st_mode & S_IFMT == S_IFDIR {
                let name = String(cString: springclean_name(node))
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

    // Handle overlapping user-selected workspaces and configured roots without counting twice.
    private func alreadyCovered(_ url: URL) -> Bool {
        var path = url.path
        while path.count > 1 {
            if covered.contains(path) { return true }
            guard let slash = path.lastIndex(of: "/") else { break }
            path.removeSubrange(slash...)
        }
        return false
    }

    private func projects(_ root: URL, catalog: Catalog) throws {
        let rules = catalog.rules
        let outputs = Dictionary(rules.outputs.flatMap { rule in rule.names.map { ($0, rule) } },
                                 uniquingKeysWith: { first, _ in first })
        let excluded = Set(rules.skip)
        try tick(root.path)
        try walk(root, namesOnly: true) { node in
            guard node.pointee.fts_level > 0 else { return true }
            let name = String(cString: springclean_name(node))
            if excluded.contains(name) { return false }
            if name == rules.outputConfig?.directory {
                let url = URL(fileURLWithPath: String(cString: node.pointee.fts_path), isDirectory: true)
                if let target = catalog.configuredOutput(url), !alreadyCovered(target) {
                    try measure(target, .projects, .build, url.deletingLastPathComponent().lastPathComponent + " · " + target.lastPathComponent)
                }
                return false
            }
            guard let rule = outputs[name] else { return true }
            let url = URL(fileURLWithPath: String(cString: node.pointee.fts_path), isDirectory: true)
            let parent = url.deletingLastPathComponent().lastPathComponent
            if let parents = rule.parents, !parents.contains(parent) { return true }
            if let markers = rule.markers, !catalog.hasMarker(url, markers) { return true }
            if alreadyCovered(url) { return false }
            if rule.split == true {
                for tree in children(url) { try measure(tree, .projects, rule.kind) }
            } else {
                try measure(url, .projects, rule.kind, parent + " · " + name)
            }
            return false
        }
    }

    func overview(home: URL = FileManager.default.homeDirectoryForCurrentUser,
                  builds: URL = URL(fileURLWithPath: "/Volumes/Builds"),
                  temp: URL = FileManager.default.temporaryDirectory,
                  environment env: [String: String] = ProcessInfo.processInfo.environment,
                  extra: [URL] = [], rules override: Rules? = nil) throws -> Scan {
        let rules = try override ?? Rules.bundled.get()
        thresholds = rules.thresholds
        signals = rules.signals
        let catalog = Catalog(home: home, builds: builds, temp: temp, env: env, rules: rules)
        let roots = rules.roots.flatMap { rule in
            rule.paths.compactMap { path -> (URL, Rules.Root)? in
                guard let url = catalog.resolve(path), url.path == url.physical.path,
                      path == "~" || url.path != home.path,
                      let stamp = try? FileStamp.read(url), stamp.isDirectory || (rule.mode == nil && stamp.isFile)
                else { return nil }
                return (url, rule)
            }
        }
        let workspaces = rules.workspaceRoots.map { home.appendingPathComponent($0) } + extra
        let reserved = Set(roots.map { $0.0.path } + workspaces.map(\.path))
        if let config = rules.outputConfig, let directory = catalog.resolve(config.home),
           let target = catalog.configuredOutput(directory) {
            try measure(target, .projects, .build)
        }
        var rootIDs = Set<Identity>()
        for workspace in workspaces {
            guard let stamp = try? FileStamp.read(workspace), stamp.isDirectory,
                  workspace.path == workspace.physical.path,
                  rootIDs.insert(Identity(device: stamp.device, inode: stamp.inode)).inserted else { continue }
            try projects(workspace, catalog: catalog)
        }
        for (root, rule) in roots {
            try tick(root.path)
            func include(_ url: URL) throws {
                guard !alreadyCovered(url), let entry = catalog.classify(url, in: rule) else { return }
                try measure(url, entry.area, entry.kind, entry.label)
            }
            switch rule.mode {
            case .none: try include(root)
            case .children:
                for child in children(root) where !reserved.contains(child.path) { try include(child) }
            case .buckets:
                for bucket in children(root) where (try? FileStamp.read(bucket).isDirectory) == true {
                    for child in children(bucket) { try include(child) }
                }
            }
        }
        scan.finish()
        return scan
    }
}
