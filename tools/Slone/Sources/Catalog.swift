import Foundation

struct Location {
    let url: URL
    let area: Area
    let kind: Kind
    let label: String?
    let split: Bool
}

struct Catalog {
    let home, builds, temp: URL
    let env: [String: String]

    // Recognize only literal [build] target-dir paths. Never source project scripts
    // or run cargo in an untrusted repository to discover metadata.
    static func cargoTarget(_ directory: URL) -> URL? {
        for name in ["config", "config.toml"] {
            let config = directory.appendingPathComponent(name)
            guard let stamp = try? FileStamp.read(config), stamp.isFile, stamp.size < 262_144,
                  let text = try? String(contentsOf: config, encoding: .utf8) else { continue }
            var build = false
            for raw in text.split(separator: "\n") {
                let line = raw.trimmingCharacters(in: .whitespaces)
                if line.hasPrefix("[") { build = line == "[build]"; continue }
                let parts = line.split(separator: "=", maxSplits: 1).map { $0.trimmingCharacters(in: .whitespaces) }
                guard build, parts.count == 2, parts[0] == "target-dir",
                      let quote = parts[1].first, quote == "\"" || quote == "'",
                      let end = parts[1].dropFirst().firstIndex(of: quote) else { continue }
                let path = String(parts[1].dropFirst()[..<end])
                guard !path.isEmpty, !path.contains("\\"), !path.hasPrefix("~") else { return nil }
                let target = URL(fileURLWithPath: path, isDirectory: true,
                                 relativeTo: directory.deletingLastPathComponent()).absoluteURL
                guard target.path == target.physical.path,
                      (try? FileStamp.read(target.appendingPathComponent(".rustc_info.json")).isFile) == true
                else { return nil }
                return target
            }
            break
        }
        return nil
    }

    func locations() -> [Location] {
        var result: [Location] = []
        func add(_ url: URL, _ area: Area, _ kind: Kind = .locked, _ label: String? = nil, split: Bool = false) {
            guard url.path != "/", !url.path.contains("/../"), url.path == url.physical.path else { return }
            result.append(Location(url: url, area: area, kind: kind, label: label, split: split))
        }
        func local(_ path: String) -> URL { home.appendingPathComponent(path) }
        func configured(_ key: String, _ fallback: String) -> URL {
            if let value = env[key], value.hasPrefix("/") { return URL(fileURLWithPath: value) }
            return local(fallback)
        }
        let cargo = configured("CARGO_HOME", ".cargo")
        let rustup = configured("RUSTUP_HOME", ".rustup")
        if let target = Self.cargoTarget(cargo) {
            add(target, .rust, .build, "Cargo · " + target.lastPathComponent)
        }
        for (root, paths) in [(cargo, ["registry", "git"]), (rustup, ["toolchains"])] {
            for path in paths { add(root.appendingPathComponent(path), .rust, split: true) }
        }
        add(cargo, .rust, split: true)
        add(rustup, .rust, split: true)
        add(builds.appendingPathComponent("kache"), .rust, .locked, "Kache · shared store")
        for key in ["CARGO_TARGET_DIR", "CARGO_BUILD_TARGET_DIR", "SCCACHE_DIR", "KACHE_DIR"] {
            if let path = env[key], path.hasPrefix("/") {
                let url = URL(fileURLWithPath: path)
                // Configuration can point anywhere. Only recognized artifact trees are removable.
                let known = FileManager.default.fileExists(atPath: url.appendingPathComponent(".rustc_info.json").path)
                add(url, .rust, known ? .build : .locked, key)
            }
        }

        // Finder-launched apps don't inherit interactive shell settings. Read Go's
        // persisted path overrides as data, without executing a shell or toolchain.
        var go = env
        let config = configured("GOENV", "Library/Application Support/go/env")
        if env["GOENV"] != "off", let file = try? FileStamp.read(config), file.isFile, file.size < 65_536,
           let text = try? String(contentsOf: config, encoding: .utf8) {
            for line in text.split(separator: "\n") {
                let pair = line.split(separator: "=", maxSplits: 1).map(String.init)
                if pair.count == 2, ["GOCACHE", "GOMODCACHE", "GOPATH", "GOTMPDIR"].contains(pair[0]),
                   go[pair[0]] == nil { go[pair[0]] = pair[1] }
            }
        }
        let goPath = go["GOPATH"]?.split(separator: ":").first.map(String.init) ?? local("go").path
        for (key, fallback, title) in [
            ("GOCACHE", local("Library/Caches/go-build").path, "Go build cache"),
            ("GOMODCACHE", goPath + "/pkg/mod", "Go module cache")
        ] {
            let path = go[key] ?? fallback
            if path.hasPrefix("/") {
                let known = path.hasSuffix("/go-build") || path.hasSuffix("/pkg/mod")
                add(URL(fileURLWithPath: path), .go, known ? .cache : .locked, title)
            }
        }
        if goPath.hasPrefix("/") { add(URL(fileURLWithPath: goPath + "/pkg/sumdb"), .go, .cache, "Go checksum database") }
        if let tmp = go["GOTMPDIR"], tmp.hasPrefix("/") { add(URL(fileURLWithPath: tmp), .go, split: true) }
        add(temp.physical, .go, split: true)
        add(temp.appendingPathComponent("rush"), .rush, split: true)
        if home.path == FileManager.default.homeDirectoryForCurrentUser.path {
            add(URL(fileURLWithPath: "/private/tmp/rush"), .rush, split: true)
        }
        for path in [".config/rush", ".rush"] { add(local(path), .rush, split: true) }
        for path in [".claude", ".codex", ".cursor", ".ollama", ".lmstudio", ".gemini", ".aider", ".copilot",
                     ".continue", ".windsurf", ".opencode", ".local/share/claude", ".local/share/opencode"] {
            add(local(path), .ai, split: true)
        }
        add(local("Library/Caches"), .caches, .cache, split: true)
        add(local(".cache"), .caches, .cache, split: true)
        add(local("Library/Logs"), .caches, .cache, split: true)
        add(local("Library/Application Support"), .support, .support, split: true)
        add(local("Library/Developer/Xcode/DerivedData"), .projects, .build, split: true)
        add(local("Library/Developer/Xcode/Archives"), .library, split: true)
        add(local("Library/Developer/CoreSimulator"), .library, .locked, "Simulator data")
        for path in ["Containers", "Group Containers", "HTTPStorages", "WebKit", "Saved Application State"] {
            add(local("Library/" + path), .library, split: true)
        }
        add(local(".config"), .hidden, split: true)
        add(home, .hidden, split: true)
        return result
    }

    func classify(_ child: URL, in root: Location) -> Location? {
        let name = child.lastPathComponent
        let key = name.lowercased()
        var area = root.area
        var kind = root.kind
        var label: String?
        switch area {
        case .rust:
            switch root.url.lastPathComponent {
            case "registry", "git": kind = .cache
            case "toolchains": break
            default:
                if ["registry", "git", "toolchains"].contains(name) { return nil }
                if ["downloads", "tmp"].contains(name) { kind = .cache }
            }
            label = root.url.lastPathComponent + " / " + name
        case .go:
            guard name.hasPrefix("go-build") else { return nil }
        case .hidden:
            if root.url.path == home.path {
                guard name.hasPrefix("."), ![".Trash", ".config", ".rustup", ".cargo", ".cache", ".claude",
                    ".codex", ".cursor", ".ollama", ".lmstudio", ".gemini", ".aider", ".copilot", ".continue",
                    ".windsurf", ".opencode", ".rush", ".local"].contains(name) else { return nil }
            } else if name == "rush" { return nil }
        case .rush:
            if name.hasPrefix(".quotas-") || name.hasPrefix("signin-") { return nil }
            label = ["tmp": "Session scratch", "systmp": "System scratch", "keep": "Saved results",
                     "sessions": "Session history", "shell-runs": "Shell runs"][name]
        case .ai:
            label = root.url.lastPathComponent + " / " + name
            if ["cache", "paste-cache", "debug"].contains(key) { kind = .cache }
        case .support, .caches, .library:
            if key == "slone" { return nil }
            if key.hasPrefix("go-build") { area = .go }
            else if ["kache", "sccache", "cargo", "rustup"].contains(key) { area = .rust; kind = .locked }
            else if key == "rush" || key.contains("com.rush.") { area = .rush }
            else if ["claude", "anthropic", "cursor", "openai", "codex", "ollama", "huggingface", "lm studio",
                     "copilot", "windsurf", "gemini", "opencode", "chatgpt"].contains(where: key.contains) {
                area = .ai
                if kind != .cache || ["ollama", "huggingface"].contains(key) { kind = .locked }
            }
        default: break
        }
        return Location(url: child, area: area, kind: kind, label: label, split: false)
    }
}
