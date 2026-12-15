import Foundation
import Darwin

// The signed bundle supplies data only. No shell, interpolation of commands or plug-ins.
struct Rules: Decodable, Sendable {
    struct Thresholds: Decodable {
        let entries, staleDays: Int
        let bytes, staleBytes: Int64
    }
    struct Signals: Decodable {
        let directories, files: [String: String]
    }
    let signals: Signals
    struct Settings: Decodable { let file: String; let keys: [String] }
    struct OutputConfig: Decodable {
        let home, directory, section, key, marker: String
        let files: [String]
    }
    struct Root: Decodable {
        enum Mode: String, Decodable { case children, buckets }
        let paths: [String]
        let area: Area
        let mode: Mode?
        let kind: Kind?
        let label: String?
        let markers, suffixes, only, exclude: [String]?
    }
    struct Match: Decodable {
        let names, paths: [String]?
        let label: String?
        let area: Area?
        let kind: Kind?
        let protect: Bool?
    }
    struct Output: Decodable {
        let names: [String]
        let kind: Kind
        let markers, parents: [String]?
        let split: Bool?
    }
    let thresholds: Thresholds
    let settings: [Settings]
    let defaults: [[String]]
    let outputConfig: OutputConfig?
    let roots: [Root]
    let matches: [Match]
    let workspaceRoots, skip: [String]
    let outputs: [Output]
    let protectedTrees: [String: [String]]

    static let bundled = Result<Rules, Error> {
        guard let url = Bundle.main.url(forResource: "Rules", withExtension: "json") else {
            throw CocoaError(.fileReadNoSuchFile)
        }
        return try JSONDecoder().decode(Self.self, from: Data(contentsOf: url))
    }
}

struct Location {
    let url: URL
    let area: Area
    let kind: Kind
    let label: String?
}

struct Catalog {
    let home: URL
    let rules: Rules
    let variables: [String: String]

    init(home: URL, builds: URL, temp: URL, env: [String: String], rules: Rules) {
        self.home = home
        self.rules = rules
        var vars = env
        vars["builds"] = builds.path
        vars["temp"] = temp.physical.path
        vars["sharedTemp"] = home.path == FileManager.default.homeDirectoryForCurrentUser.path ? "/private/tmp" : nil
        // Finder-launched apps can lack shell overrides. Only read declared literal assignments.
        var resolved = vars
        for pair in rules.defaults where pair.count == 2 && resolved[pair[0]] == nil {
            resolved[pair[0]] = Self.resolve(pair[1], home, resolved)?.path
        }
        for setting in rules.settings {
            guard let file = Self.resolve(setting.file, home, resolved), let lines = Self.lines(file) else { continue }
            for line in lines {
                let pair = line.split(separator: "=", maxSplits: 1).map(String.init)
                if pair.count == 2, setting.keys.contains(pair[0]), env[pair[0]] == nil {
                    vars[pair[0]] = pair[1]
                }
            }
        }
        // Recompute derived defaults after configuration overrides.
        for pair in rules.defaults where pair.count == 2 && vars[pair[0]] == nil {
            vars[pair[0]] = Self.resolve(pair[1], home, vars)?.path
        }
        variables = vars
    }

    private static func resolve(_ path: String, _ home: URL, _ vars: [String: String]) -> URL? {
        let parts = path.split(separator: "/", maxSplits: 1)
        guard let head = parts.first else { return nil }
        let base: URL
        if head == "~" { base = home }
        else if head.first == "$", let value = vars[String(head.dropFirst())],
                value.hasPrefix("/"), value != "/" { base = URL(fileURLWithPath: value) }
        else { return nil }
        let url = parts.count == 1 ? base : base.appendingPathComponent(String(parts[1]))
        guard !url.pathComponents.contains(".."), url.path != "/" else { return nil }
        return url
    }

    func resolve(_ path: String) -> URL? { Self.resolve(path, home, variables) }

    private static func lines(_ file: URL) -> [Substring]? {
        guard let stamp = try? FileStamp.read(file), stamp.isFile, stamp.size < 262_144,
              file.path == file.physical.path, let text = try? String(contentsOf: file, encoding: .utf8) else { return nil }
        return text.split(separator: "\n")
    }

    func configuredOutput(_ directory: URL) -> URL? {
        guard let rule = rules.outputConfig else { return nil }
        for name in rule.files {
            guard let lines = Self.lines(directory.appendingPathComponent(name)) else { continue }
            var inside = false
            for raw in lines {
                let line = raw.trimmingCharacters(in: .whitespaces)
                if line.hasPrefix("[") { inside = line == "[\(rule.section)]"; continue }
                let parts = line.split(separator: "=", maxSplits: 1).map { $0.trimmingCharacters(in: .whitespaces) }
                guard inside, parts.count == 2, parts[0] == rule.key,
                      let quote = parts[1].first, quote == "\"" || quote == "'",
                      let end = parts[1].dropFirst().firstIndex(of: quote) else { continue }
                let path = String(parts[1].dropFirst()[..<end])
                guard !path.isEmpty, !path.contains("\\"), !path.hasPrefix("~") else { return nil }
                let target = URL(fileURLWithPath: path, isDirectory: true,
                                 relativeTo: directory.deletingLastPathComponent()).absoluteURL
                guard target.path == target.physical.path, target.path != "/", target.path != home.path,
                      hasMarker(target, [rule.marker]) else { return nil }
                return target
            }
            break
        }
        return nil
    }

    func hasMarker(_ url: URL, _ markers: [String]) -> Bool {
        markers.contains { (try? FileStamp.read(url.appendingPathComponent($0)).isFile) == true }
    }

    func classify(_ url: URL, in root: Rules.Root) -> Location? {
        let name = url.lastPathComponent
        func matches(_ text: String, _ patterns: [String]) -> Bool {
            patterns.contains { fnmatch($0, text, FNM_CASEFOLD) == 0 }
        }
        guard !["springclean", "local.springclean.mac"].contains(name.lowercased()),
              matches(name, root.only ?? ["*"]), !matches(name, root.exclude ?? []) else { return nil }
        if root.area == .temporary {
            var info = stat()
            guard lstat(url.path, &info) == 0, info.st_uid == getuid() else { return nil }
        }
        var area = root.area
        var kind = root.kind ?? .locked
        var label = root.label
        if root.mode == .buckets || (area == .hidden && url.deletingLastPathComponent().path != home.path) {
            label = url.deletingLastPathComponent().lastPathComponent + " / " + name
        }
        for rule in rules.matches {
            if let names = rule.names, !matches(name, names) { continue }
            if let paths = rule.paths, !matches(url.path, paths) { continue }
            if let title = rule.label { label = name + " · " + title }
            area = rule.area ?? area
            kind = rule.protect == true ? .locked : rule.kind ?? kind
            break
        }
        // A path match may refine an explicitly managed cache. Never promote personal data.
        if root.kind == nil && root.area != .hidden { kind = .locked }
        if let markers = root.markers, !hasMarker(url, markers) { kind = .locked }
        if let suffixes = root.suffixes, !suffixes.contains(where: url.path.hasSuffix) { kind = .locked }
        return Location(url: url, area: area, kind: kind, label: label)
    }
}
