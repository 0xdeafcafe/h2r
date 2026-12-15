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

enum Area: String, CaseIterable, Identifiable, Sendable {
    case caches = "Caches"
    case support = "Application Support"
    case rust = "Rust"
    case go = "Go"
    case rush = "Rush"
    case ai = "AI tools"
    case projects = "Workspaces"
    case hidden = "Dotfiles"
    case library = "Library"
    case folder = "Folder"
    var id: Self { self }

    var detail: String {
        switch self {
        case .caches: "App caches, local package stores and logs. Quit the owning app before clearing its cache."
        case .support: "Apps keep databases, settings and personal documents here. Inspect the contents before moving anything."
        case .rust: "Cargo downloads, project targets, compiler caches and rustup. Toolchains and settings are inspection only."
        case .go: "Go build artifacts, downloaded modules and temporary builds. Modules may need network access to rebuild."
        case .rush: "Session folders, scratch space, kept results and logs. Active work and saved sessions are protected."
        case .ai: "Local models, agent sessions, editor state and AI caches. History and model stores are inspection only."
        case .projects: "Workspace dependencies, build output and agent worktrees. Source trees stay protected."
        case .hidden: "Hidden files and settings in your home folder. Inspect these in Finder."
        case .library: "Developer tools, device backups and other Library data. Some locations may require additional access."
        case .folder: "Inspect this folder by size. Double-click a folder to explore it."
        }
    }
}

enum Kind: String, Sendable {
    case cache = "Cache"
    case build = "Build output"
    case support = "App data"
    case locked = "Inspect only"
    case copy = "Duplicate"
    var warning: String {
        switch self {
        case .cache: "Rebuilding may take time and require downloads."
        case .build: "Stop builds and close the workspace first. The next build will be slower."
        case .support: "May contain documents, databases and account settings. Removing it can reset the app."
        case .locked: "Protected from removal in Slone."
        case .copy: "Slone will verify the remaining copy before moving this file."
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
        area = .rust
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
