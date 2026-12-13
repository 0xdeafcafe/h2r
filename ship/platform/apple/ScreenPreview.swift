import Darwin
import Foundation

/// A paired Mac copies a single screen into the private app cache, then
/// creates an empty ready file. No socket or per-frame filesystem work.
final class ScreenPreview {
    private let source: DispatchSourceFileSystemObject
    private static let payload = "screen.yaml"
    private static let marker = "ready"
    private static let limit = 1 << 20

    init?(caches: String, reload: @escaping (String, String) -> Void) {
        let path = caches + "/H2Preview"
        guard mkdir(path, 0o700) == 0 || errno == EEXIST else {
            NSLog("H2Preview: couldn't create cache directory (%d)", errno)
            return nil
        }
        let dir = open(path, O_DIRECTORY | O_RDONLY | O_NOFOLLOW | O_CLOEXEC)
        guard dir >= 0 else {
            NSLog("H2Preview: couldn't open cache directory (%d)", errno)
            return nil
        }
        // Discard requests left by a previous launch, including a payload
        // whose ready marker hasn't arrived yet.
        for file in [Self.marker, Self.payload] {
            guard unlinkat(dir, file, 0) == 0 || errno == ENOENT else {
                NSLog("H2Preview: couldn't clear stale request (%d)", errno)
                close(dir)
                return nil
            }
        }
        let queue = DispatchQueue(label: "H2Preview", qos: .utility)
        source = DispatchSource.makeFileSystemObjectSource(
            fileDescriptor: dir, eventMask: .write, queue: queue)
        let consume = {
            if let (name, yaml) = ScreenPreview.consume(dir) { reload(name, yaml) }
        }
        // A transfer can finish between clearing the directory and the
        // kernel registering the source. Check once on registration too.
        source.setRegistrationHandler(handler: consume)
        source.setEventHandler(handler: consume)
        source.setCancelHandler { close(dir) }
        source.activate()
    }

    deinit { source.cancel() }

    /// Use only directory-relative descriptors. Never follow a symlink
    /// or block the worker on a special file. Remove ready last so its
    /// disappearance means the payload has been consumed.
    static func consume(_ dir: Int32) -> (String, String)? {
        var markerInfo = stat()
        guard fstatat(dir, marker, &markerInfo, AT_SYMLINK_NOFOLLOW) == 0 else { return nil }
        defer { unlinkat(dir, payload, 0); unlinkat(dir, marker, 0) }
        guard markerInfo.st_mode & S_IFMT == S_IFREG, markerInfo.st_size == 0 else {
            NSLog("H2Preview: expected an empty ready file")
            return nil
        }
        let fd = openat(dir, payload, O_RDONLY | O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC)
        guard fd >= 0 else {
            NSLog("H2Preview: couldn't open screen.yaml (%d)", errno)
            return nil
        }
        let file = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
        defer { try? file.close() }
        var info = stat()
        guard fstat(fd, &info) == 0, info.st_mode & S_IFMT == S_IFREG,
              info.st_size > 0, info.st_size <= limit,
              let data = try? file.read(upToCount: limit + 1), data.count == info.st_size,
              let request = parse(data) else {
            NSLog("H2Preview: expected a screen name, newline and UTF-8 YAML within 1 MiB")
            return nil
        }
        return request
    }

    static func parse(_ data: Data) -> (String, String)? {
        guard data.count <= limit, !data.contains(0), let lf = data.firstIndex(of: 10),
              lf > 0, lf <= 128, let name = String(data: data[..<lf], encoding: .utf8),
              name.range(of: #"\A[A-Za-z0-9_-][A-Za-z0-9_.-]*\z"#, options: .regularExpression) != nil,
              !name.contains(".."),
              let yaml = String(data: data[(lf + 1)...], encoding: .utf8), !yaml.isEmpty
        else { return nil }
        return (name, yaml)
    }
}
