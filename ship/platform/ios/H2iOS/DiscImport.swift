import Darwin
import Foundation

/// The same handoff as a cable transfer. Only the Rust host validates a
/// finished disc against the installed game and moves it to Games/halo2.iso.
struct DiscImport {
    let games: URL
    private var incoming: URL { games.appending(path: "Incoming") }
    private var ready: URL { incoming.appending(path: "ready") }

    var hasDisc: Bool {
        let files = FileManager.default
        return files.fileExists(atPath: ready.path)
            || files.fileExists(atPath: games.appending(path: "halo2.iso").path)
    }

    enum ImportError: LocalizedError {
        case invalidISO, invalidFolder, incompleteCopy

        var errorDescription: String? {
            switch self {
            case .invalidISO: return "Choose one nonempty Halo 2 .iso file."
            case .invalidFolder: return "Games and Incoming must be folders, not links."
            case .incompleteCopy: return "The ISO copy was incomplete. Check free space and try again."
            }
        }
    }

    /// Called off the main thread. Coordinate the security-scoped read
    /// so a Files provider can materialize the image before we copy it.
    func stage(_ source: URL) throws {
        guard source.pathExtension.lowercased() == "iso" else { throw ImportError.invalidISO }
        let scoped = source.startAccessingSecurityScopedResource()
        defer { if scoped { source.stopAccessingSecurityScopedResource() } }
        let files = FileManager.default
        for folder in [games, incoming] {
            if !files.fileExists(atPath: folder.path) {
                try files.createDirectory(at: folder, withIntermediateDirectories: false)
            }
            guard try files.attributesOfItem(atPath: folder.path)[.type] as? FileAttributeType == .typeDirectory else {
                throw ImportError.invalidFolder
            }
        }
        let staging = try files.url(for: .itemReplacementDirectory, in: .userDomainMask,
                                    appropriateFor: incoming, create: true)
        defer { try? files.removeItem(at: staging) }
        var temp = staging.appending(path: "halo2.iso")
        var error: NSError?
        var result: Result<UInt64, Error>?
        NSFileCoordinator().coordinate(readingItemAt: source, options: [], error: &error) { url in
            result = Result {
                // Avoid stale metadata cached on the provider's URL after
                // the user replaces a file and picks the same path again.
                let info = try files.attributesOfItem(atPath: url.path)
                guard info[.type] as? FileAttributeType == .typeRegular,
                      let size = info[.size] as? UInt64, size > 0 else {
                    throw ImportError.invalidISO
                }
                try files.copyItem(at: url, to: temp)
                guard try files.attributesOfItem(atPath: temp.path)[.size] as? UInt64 == size else {
                    throw ImportError.incompleteCopy
                }
                return size
            }
        }
        if let error { throw error }
        guard let result else { throw ImportError.incompleteCopy }
        let size = try result.get()
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try temp.setResourceValues(values)

        // A previous failed transfer can have a ready marker. Clear it
        // only once the replacement is complete and ready for publication.
        try Data("0".utf8).write(to: ready, options: .atomic)
        if rename(temp.path, incoming.appending(path: "halo2.iso").path) != 0 {
            throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO)
        }
        try Data(String(size).utf8).write(to: ready, options: .atomic)
    }
}
