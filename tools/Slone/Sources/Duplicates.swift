import CryptoKit
import Darwin
import Foundation

enum Duplicates {
    private static let sampleSize: Int64 = 16 * 1024
    private static let chunkSize = 1024 * 1024

    private struct Identity: Hashable {
        let device: Int32
        let inode: UInt64
    }

    static func find(_ files: [DiskItem], progress: (Int, Int) -> Void) throws -> [[DiskItem]] {
        var seen = Set<Identity>()
        var bySize: [Int64: [DiskItem]] = [:]
        for item in files {
            try Task.checkCancellation()
            let stamp = item.stamp
            guard stamp.isFile, stamp.links == 1, stamp.size > 0,
                  seen.insert(Identity(device: stamp.device, inode: stamp.inode)).inserted else { continue }
            bySize[stamp.size, default: []].append(item)
        }

        let total = bySize.values.reduce(0) { $0 + ($1.count > 1 ? $1.count : 0) }
        var done = 0
        progress(done, total)
        var result: [[DiskItem]] = []
        for (size, candidates) in bySize where candidates.count > 1 {
            // Avoid reading entire unrelated files that happen to have the same size.
            let samples = try buckets(candidates, limit: sampleSize)
            for sample in samples where sample.count > 1 {
                let matches = size <= sampleSize ? [sample] : try buckets(sample, limit: size)
                for group in matches where group.count > 1 {
                    // Hashes only narrow the search. Verify the bytes before suggesting removal.
                    var verified: [[DiskItem]] = []
                    for item in group.sorted(by: { $0.url.path < $1.url.path }) {
                        if let index = try verified.firstIndex(where: { try equal($0[0], item) }) {
                            verified[index].append(item)
                        } else {
                            verified.append([item])
                        }
                    }
                    result.append(contentsOf: verified.filter { $0.count > 1 })
                }
            }
            done += candidates.count
            progress(done, total)
        }
        try Task.checkCancellation()
        return result.sorted { savings($0) > savings($1) }
    }

    private static func savings(_ group: [DiskItem]) -> Int64 {
        group[0].stamp.size * Int64(group.count - 1)
    }

    private static func buckets(_ files: [DiskItem], limit: Int64) throws -> [[DiskItem]] {
        var groups: [SHA256.Digest: [DiskItem]] = [:]
        for item in files {
            try Task.checkCancellation()
            do {
                let key = try withFile(item) { handle in
                    var hash = SHA256()
                    var remaining = min(item.stamp.size, limit)
                    while remaining > 0 {
                        try Task.checkCancellation()
                        let count = min(chunkSize, Int(remaining))
                        hash.update(data: try read(handle, count))
                        remaining -= Int64(count)
                    }
                    return hash.finalize()
                }
                groups[key, default: []].append(item)
            } catch is CancellationError {
                throw CancellationError()
            } catch {
                // A missing, changed or inaccessible file cannot be a candidate.
                continue
            }
        }
        return Array(groups.values)
    }

    static func equal(_ a: DiskItem, _ b: DiskItem) throws -> Bool {
        try Task.checkCancellation()
        guard a.stamp.size == b.stamp.size,
              a.stamp.device != b.stamp.device || a.stamp.inode != b.stamp.inode else { return false }
        do {
            return try withFile(a) { lhs in
                try withFile(b) { rhs in
                    var remaining = a.stamp.size
                    while remaining > 0 {
                        try Task.checkCancellation()
                        let count = min(chunkSize, Int(remaining))
                        guard try read(lhs, count) == read(rhs, count) else { return false }
                        remaining -= Int64(count)
                    }
                    return true
                }
            }
        } catch is CancellationError {
            throw CancellationError()
        } catch {
            return false
        }
    }

    private static func read(_ handle: FileHandle, _ count: Int) throws -> Data {
        guard let data = try handle.read(upToCount: count), data.count == count else {
            throw CocoaError(.fileReadUnknown)
        }
        return data
    }

    private static func withFile<T>(_ item: DiskItem, _ body: (FileHandle) throws -> T) throws -> T {
        guard item.stamp.isFile, item.stamp.links == 1 else { throw CocoaError(.fileReadUnknown) }
        // Refuse links anywhere in the path. A replacement FIFO must not block the scanner.
        let fd = item.url.withUnsafeFileSystemRepresentation { path -> Int32 in
            guard let path else { return -1 }
            return Darwin.open(path, O_RDONLY | O_CLOEXEC | O_NOFOLLOW_ANY | O_NONBLOCK)
        }
        guard fd >= 0 else { throw CocoaError(.fileReadUnknown) }
        let handle = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
        defer { try? handle.close() }
        var info = stat()
        guard fstat(fd, &info) == 0, FileStamp(info) == item.stamp else {
            throw CocoaError(.fileReadUnknown)
        }
        let result = try body(handle)
        guard fstat(fd, &info) == 0, FileStamp(info) == item.stamp,
              try FileStamp.read(item.url) == item.stamp else { throw CocoaError(.fileReadUnknown) }
        return result
    }
}
