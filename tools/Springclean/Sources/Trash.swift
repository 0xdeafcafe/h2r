import Darwin
import Foundation

struct TrashRecord: Identifiable, Codable, Sendable {
    let id: UUID
    let original: URL
    let trashed: URL
    let date: Date
    fileprivate let stamp: FileStamp
}

private struct TrashError: LocalizedError {
    let message: String
    var errorDescription: String? { message }

    init(_ message: String) { self.message = message }
}

/// One writer owns both Finder operations and the on-disk recovery list.
final class TrashStore {
    private let home: URL
    private let journal: URL
    private let trash: (URL) throws -> URL
    private(set) var history: [TrashRecord]

    convenience init() throws {
        try self.init(home: FileManager.default.homeDirectoryForCurrentUser) { url in
            var destination: NSURL?
            try FileManager.default.trashItem(at: url, resultingItemURL: &destination)
            guard let destination else {
                throw TrashError("Moved to Trash. Open Trash in Finder to put it back.")
            }
            return destination as URL
        }
    }

    init(home: URL, trash: @escaping (URL) throws -> URL) throws {
        self.home = home
        self.trash = trash
        let directory = home.appendingPathComponent("Library/Application Support/local.springclean.mac")
        journal = directory.appendingPathComponent("Trash.json")
        do {
            history = try JSONDecoder().decode([TrashRecord].self, from: Data(contentsOf: journal))
        } catch CocoaError.fileReadNoSuchFile {
            history = []
        }
    }

    static func allows(_ url: URL) -> Bool {
        allows(url, home: FileManager.default.homeDirectoryForCurrentUser)
    }

    private static func allows(_ url: URL, home: URL) -> Bool {
        // Compare conservatively even on case-sensitive disks.
        let path = url.path.lowercased()
        let bundle = Bundle.main.bundleURL
        let app = (bundle.pathExtension == "app" ? bundle : (Bundle.main.executableURL ?? bundle))
            .path.lowercased()
        let parts = url.pathComponents.map { $0.lowercased() }
        guard url.isFileURL, path != app, !app.hasPrefix(path + "/"), !path.hasPrefix(app + "/"),
              !parts.contains(where: { [".trash", ".trashes", ".", ".."].contains($0) })
        else { return false }

        let prefix = home.path.lowercased() + "/"
        if path.hasPrefix(prefix) {
            let local = String(path.dropFirst(prefix.count))
            func within(_ root: String) -> Bool { local == root || local.hasPrefix(root + "/") }
            if within("library") {
                if within("library/application support/local.springclean.mac") ||
                    within("library/application support/springclean") ||
                    within("library/application support/mobilesync") ||
                    within("library/application support/clouddocs") { return false }
                let roots = ["caches", "logs", "developer/xcode/deriveddata",
                             "application support", "developer/xcode/archives"]
                return roots.contains { local.hasPrefix("library/" + $0 + "/") }
            }
            guard let rules = try? Rules.bundled.get() else { return false }
            for (root, exceptions) in rules.protectedTrees where within(root) {
                return exceptions.contains { within(root + "/" + $0) }
            }
            if [".config", ".ssh", ".gnupg", ".aws", ".netrc", ".git-credentials"].contains(where: within) {
                return false
            }
            return !["applications", "desktop", "documents", "downloads", "movies", "music",
                     "pictures", "public"].contains(local)
        }
        return parts.count > 3 && parts[1] == "volumes" &&
            !["system", "library", "applications", "users", "private", "backups.backupdb"].contains(parts[3])
    }

    private func verify(_ url: URL, stamp: FileStamp) throws {
        let fd = open(url.path, O_RDONLY | O_CLOEXEC | O_NOFOLLOW_ANY | O_NONBLOCK)
        guard fd >= 0 else { throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO) }
        defer { close(fd) }
        var info = stat()
        guard fstat(fd, &info) == 0, FileStamp(info) == stamp, stamp.isFile || stamp.isDirectory,
              try FileStamp.read(url) == stamp else {
            throw TrashError("The item moved or changed. Scan again or check Trash in Finder.")
        }
    }

    func move(_ item: DiskItem, openPaths: Set<String> = []) throws {
        guard item.kind != .locked, item.issues == 0, Self.allows(item.url, home: home) else {
            throw TrashError("Springclean protects this location.")
        }
        try FileManager.default.createDirectory(at: journal.deletingLastPathComponent(),
                                                withIntermediateDirectories: true,
                                                attributes: [.posixPermissions: 0o700])
        if item.kind == .copy {
            guard let keeper = item.keeper, let other = try? DiskItem(url: keeper),
                  try Duplicates.equal(item, other) else {
                throw TrashError("No matching copy remains at the expected location. Scan again.")
            }
        }
        if item.stamp.isDirectory, try !Scanner().unchanged(item) {
            throw TrashError("The contents changed after scanning. Check for active work and scan again.")
        }
        let prefix = item.url.path + "/"
        if openPaths.contains(item.id) || openPaths.contains(where: { $0.hasPrefix(prefix) }) {
            throw TrashError("Still in use. Close the app or stop the running task first.")
        }
        try verify(item.url, stamp: item.stamp)
        let destination = try trash(item.url)
        history.insert(TrashRecord(id: UUID(), original: item.url, trashed: destination,
                                   date: Date(), stamp: item.stamp), at: 0)
        try save("Moved to Trash")
    }

    // Take one snapshot per confirmed batch, without recursively opening every
    // target via lsof +D. Do not retain or log the list of open paths.
    static func openPaths() throws -> Set<String> {
        let task = Process()
        task.executableURL = URL(fileURLWithPath: "/usr/sbin/lsof")
        task.arguments = ["-nP", "-F0n", "-u", String(getuid())]
        let pipe = Pipe()
        task.standardOutput = pipe
        task.standardError = FileHandle.nullDevice
        try task.run()
        let fields = pipe.fileHandleForReading.readDataToEndOfFile().split(separator: 0)
        task.waitUntilExit()
        let paths = Set(fields.compactMap { field -> String? in
            let value = field.drop(while: { $0 == 10 })
            guard value.starts(with: [110, 47]) else { return nil } // n/absolute/path
            return String(bytes: value.dropFirst(), encoding: .utf8)
        })
        guard task.terminationStatus == 0, !paths.isEmpty else {
            throw TrashError("Springclean couldn't check for open files. No items were moved.")
        }
        return paths
    }

    func restore(_ record: TrashRecord) throws {
        guard let index = history.firstIndex(where: { $0.id == record.id }) else {
            throw TrashError("This item is no longer in Springclean’s history.")
        }
        let entry = history[index]
        let parent = entry.trashed.deletingLastPathComponent()
        let parts = parent.pathComponents
        let onVolume = parts.count == 5 && parts[1] == "Volumes" &&
            parts[3] == ".Trashes" && parts[4] == String(getuid())
        guard parent.path == home.path + "/.Trash" || onVolume,
              Self.allows(entry.original, home: home) else {
            throw TrashError("Open Trash in Finder to restore this item.")
        }
        try verify(entry.trashed, stamp: entry.stamp)
        // A separate existence check would race another writer at the original path.
        let flags = UInt32(RENAME_EXCL | RENAME_NOFOLLOW_ANY)
        if renamex_np(entry.trashed.path, entry.original.path, flags) != 0 {
            let code = errno
            if code == EEXIST {
                throw TrashError("Another item uses that name. Move or rename it before restoring.")
            }
            throw POSIXError(POSIXErrorCode(rawValue: code) ?? .EIO)
        }
        history.remove(at: index)
        try save("Restored")
    }

    private func save(_ action: String) throws {
        do {
            try JSONEncoder().encode(history).write(to: journal, options: .atomic)
        } catch {
            throw TrashError("\(action), but history could not be saved. \(error.localizedDescription)")
        }
    }
}
