import Foundation
import Darwin

struct FileStamp: Codable, Equatable, Sendable {
    let device: Int32
    let inode: UInt64
    let size: Int64
    let links: UInt16
    let mode: UInt16
    let seconds, nanos: Int
    var isFile: Bool { mode == S_IFREG }
    var isDirectory: Bool { mode == S_IFDIR }

    init(_ info: stat) {
        device = info.st_dev
        inode = info.st_ino
        size = info.st_size
        links = info.st_nlink
        mode = info.st_mode & S_IFMT
        seconds = info.st_mtimespec.tv_sec
        nanos = info.st_mtimespec.tv_nsec
    }

    static func read(_ url: URL) throws -> FileStamp {
        var info = stat()
        guard lstat(url.path, &info) == 0 else {
            throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO)
        }
        return FileStamp(info)
    }
}

enum Area: String, Decodable, CaseIterable, Identifiable, Sendable {
    case caches = "Caches"
    case support = "Application Support"
    case temporary = "Temporary files"
    case trash = "Trash"
    case personal = "Home folders"
    case projects = "Workspaces"
    case hidden = "Hidden files"
    case library = "Library"
    case folder = "Folder"
    var id: Self { self }

    var detail: String {
        switch self {
        case .caches: "App caches, local package stores and logs. Quit the owning app before clearing its cache."
        case .support: "Apps keep databases, settings and personal documents here. Review their contents in Finder."
        case .temporary: "Temporary files can belong to running apps. Review them in Finder."
        case .trash: "Items in your Trash still take up space. Use Finder to put them back or empty Trash."
        case .personal: "Review your local folders by size. Personal files are protected."
        case .projects: "Workspace dependencies, build output and agent worktrees. Source trees stay protected."
        case .hidden: "Hidden files and settings in your home folder. Inspect these in Finder."
        case .library: "Developer tools, device backups and other Library data. Some locations may require additional access."
        case .folder: "Inspect this folder by size. Double-click a folder to explore it."
        }
    }
}

enum Kind: String, Decodable, Sendable {
    case cache = "Cache"
    case build = "Build output"
    case locked = "Inspect only"
    case copy = "Duplicate"
    var warning: String {
        switch self {
        case .cache: "Rebuilding may take time and require downloads."
        case .build: "Stop builds and close the workspace first. The next build will be slower."
        case .locked: "Protected from removal in Springclean."
        case .copy: "Springclean will verify the remaining copy before moving this file."
        }
    }
}

struct DiskItem: Identifiable, Sendable {
    let url: URL
    let stamp: FileStamp
    var area: Area = .folder
    var kind: Kind = .locked
    var label: String?
    var bytes: Int64 = 0
    var shared: Int64 = 0
    var latest: Int = 0
    var count = 0
    var issues = 0
    // Order-independent digest of descendant metadata for the final recheck.
    var treeSignature: UInt64 = 0
    var keeper: URL?
    var crowded: (url: URL, count: Int)?
    var finding: String?
    var signal: (url: URL, label: String, bytes: Int64)?
    var id: String { url.path }
    var name: String { label ?? url.lastPathComponent }
    var date: Date { Date(timeIntervalSince1970: Double(latest)) }
    var selectable: Bool { kind != .locked && issues == 0 && TrashStore.allows(url) }

    init(url: URL) throws {
        self.url = url
        stamp = try FileStamp.read(url)
        latest = stamp.seconds
    }

    #if TESTING
    init(previewPath: String, kind: Kind, bytes: Int64, days: Int) {
        url = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent(previewPath)
        var fixture = stat()
        fixture.st_mode = S_IFDIR
        stamp = FileStamp(fixture)
        self.bytes = bytes
        self.kind = kind
        area = .projects
        latest = Int(Date().timeIntervalSince1970) - days * 86400
    }
    #endif
}

struct Scan: Sendable {
    var items: [DiskItem] = []
    var issues = 0
    var files = 0
    var date = Date()
    var bytes: Int64 { items.reduce(0) { $0 + $1.bytes } }
    mutating func finish() {
        date = Date()
        items.sort { $0.bytes > $1.bytes }
    }
}

struct DiskSpace {
    var name = "Macintosh HD"
    var total: Int64 = 0
    var free: Int64 = 0
    init(_ url: URL = FileManager.default.homeDirectoryForCurrentUser) {
        if let values = try? url.resourceValues(forKeys: [.volumeTotalCapacityKey, .volumeAvailableCapacityKey, .volumeNameKey]) {
            name = values.volumeName ?? name
            total = Int64(values.volumeTotalCapacity ?? 0)
            free = Int64(values.volumeAvailableCapacity ?? 0)
        }
    }
}

extension URL {
    // Foundation shortens /private/tmp to /tmp, which fails O_NOFOLLOW_ANY.
    var physical: URL {
        guard let resolved = realpath(path, nil) else { return self }
        defer { free(resolved) }
        return URL(fileURLWithPath: String(cString: resolved))
    }
}

extension DiskItem {
    mutating func assess(_ limits: Rules.Thresholds, now: Date = Date()) {
        finding = nil
        if let crowded {
            finding = "\(crowded.count.formatted()) items in \(crowded.url.lastPathComponent)"
        } else if let signal, signal.bytes >= limits.staleBytes {
            finding = signal.label + " · " + sizeText(signal.bytes)
        } else if kind == .cache, bytes >= limits.staleBytes,
                  now.timeIntervalSince(date) >= Double(limits.staleDays) * 86400 {
            finding = "Cache unchanged for at least \(limits.staleDays) days"
        } else if bytes >= limits.bytes {
            finding = area == .trash ? "Still in Trash" : stamp.isFile ? "Large file" : "\(count.formatted()) files on disk"
        }
    }
}
