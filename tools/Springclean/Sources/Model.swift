import SwiftUI

enum Page: Hashable {
    case overview, group(Area), cleanup, findings, growth, duplicates, history, settings
    var title: String {
        switch self {
        case .overview: "Overview"
        case .cleanup: "Cleanup"
        case .findings: "Worth a look"
        case .group(let area): area.rawValue
        case .growth: "What's growing"
        case .duplicates: "Duplicates"
        case .history: "Recently removed"
        case .settings: "Settings"
        }
    }
}

struct Drill {
    let url: URL
    let kind: Kind
    var scan: Scan
}

extension Scan {
    mutating func remove(_ removed: [DiskItem]) {
        for item in removed {
            items.removeAll { $0.id == item.id || $0.id.hasPrefix(item.id + "/") }
            if let parent = items.firstIndex(where: { item.id.hasPrefix($0.id + "/") }) {
                items[parent].bytes = max(0, items[parent].bytes - item.bytes)
                // Remeasure the modified parent before offering it for removal.
                items[parent].kind = .locked
                items[parent].finding = nil
                items[parent].crowded = nil
                items[parent].signal = nil
            }
        }
    }
}

@MainActor
final class Model: ObservableObject {
    @Published var space = DiskSpace()
    @Published var report: Scan?
    @Published var previous: [String: Int64] = [:]
    @Published var page: Page = .overview
    @Published var path: [Drill] = []
    @Published var duplicateReport: Scan?
    @Published var selection = Set<String>()
    @Published var query = ""
    @Published var progress: ScanStatus?
    @Published var busy = false
    @Published var error: String?
    @Published var history: [TrashRecord] = []
    @Published var undoBatch: [TrashRecord] = []
    @Published var movedBytes: Int64 = 0
    @Published var candidates: [DiskItem] = []
    @Published var roots: [String] = UserDefaults.standard.stringArray(forKey: "workspaces") ?? [] {
        didSet { UserDefaults.standard.set(roots, forKey: "workspaces") }
    }
    private var worker: Task<Scan, Error>?
    private var drilling = false

    init() {
        do { history = try TrashStore().history } catch { self.error = error.localizedDescription }
    }


    var items: [DiskItem] { report?.items ?? [] }
    var reviewBytes: Int64 { candidates.reduce(0) { $0 + $1.bytes } }
    func updateReport(_ result: Scan) {
        report = result
        candidates = result.items.filter { ($0.kind == .cache || $0.kind == .build) && $0.bytes > 0 && $0.selectable }
    }
    var groups: [(area: Area, size: Int64)] {
        let totals = Dictionary(grouping: items, by: \.area).mapValues { $0.reduce(0) { $0 + $1.bytes } }
        return totals.map { ($0.key, $0.value) }.sorted { $0.1 == $1.1 ? $0.0.rawValue < $1.0.rawValue : $0.1 > $1.1 }
    }
    func delta(_ item: DiskItem) -> Int64 { item.bytes - (previous[item.id] ?? item.bytes) }
    var rows: [DiskItem] {
        if let drill = path.last { return drill.scan.items }
        switch page {
        case .cleanup: return candidates
        case .findings: return items.filter { $0.finding != nil }.map { item in
            var copy = item
            copy.kind = .locked
            return copy
        }
        case .group(let area): return items.filter { $0.area == area }
        case .growth: return items.filter { delta($0) > 0 }.sorted { delta($0) > delta($1) }
        case .duplicates: return duplicateReport?.items ?? []
        default: return items
        }
    }
    var selected: [DiskItem] { rows.filter { selection.contains($0.id) } }
    func resetList() { selection.removeAll(); query = "" }
    func navigate(_ destination: Page) {
        guard !busy else { return }
        if drilling { cancel() }
        path.removeAll()
        resetList()
        page = destination
    }

    func chooseFolder(_ action: (URL) -> Void) {
        let picker = NSOpenPanel()
        picker.canChooseFiles = false
        picker.canChooseDirectories = true
        picker.prompt = "Choose folder"
        if picker.runModal() == .OK, let url = picker.url { action(url.physical) }
    }

    func start() {
        guard !busy, worker == nil else { return }
        if page == .settings || page == .history || page == .duplicates { navigate(.overview) }
        let extras = roots.map { URL(fileURLWithPath: $0) }
        run({ try $0.overview(extra: extras) }) { result in
            let defaults = UserDefaults.standard
            self.previous = defaults.dictionary(forKey: "sizes") as? [String: Int64] ?? [:]
            let sizes = Dictionary(uniqueKeysWithValues: result.items.map { ($0.id, $0.bytes) })
            defaults.set(sizes, forKey: "sizes")
            self.path.removeAll()
            self.resetList()
            self.updateReport(result)
            self.space = DiskSpace()
        }
    }

    func explore(_ item: DiskItem) {
        guard progress == nil, !busy else { return }
        guard item.stamp.isDirectory else { reveal(item.url); return }
        drilling = true
        run({ try $0.folder(item.url, kind: item.kind) }) { result in
            self.resetList()
            self.path.append(Drill(url: item.url, kind: item.kind, scan: result))
        }
    }

    func findCopies() {
        chooseFolder { url in
            navigate(.duplicates)
            run({ try $0.duplicates(url) }) { self.duplicateReport = $0 }
        }
    }

    private func run(_ operation: @escaping (Scanner) throws -> Scan, deliver: @escaping (Scan) -> Void) {
        guard worker == nil, !busy else { return }
        progress = ScanStatus(path: "Preparing scan", files: 0, bytes: 0)
        let task = Task.detached(priority: .utility) {
            let scanner = Scanner { status in
                Task { @MainActor in if self.worker != nil { self.progress = status } }
            }
            return try operation(scanner)
        }
        worker = task
        Task {
            defer { worker = nil; progress = nil; drilling = false }
            do {
                let result = try await task.value
                if !task.isCancelled { deliver(result) }
            } catch is CancellationError { } catch { self.error = error.localizedDescription }
        }
    }

    func cancel() { worker?.cancel() }

    func move(_ entries: [DiskItem]) {
        guard !entries.isEmpty else { return }
        change(moving: entries) { store in
            let openPaths = try TrashStore.openPaths()
            var failures: [String] = []
            for item in entries {
                do { try store.move(item, openPaths: openPaths) }
                catch { failures.append(item.name + " · " + error.localizedDescription) }
            }
            return failures
        }
    }

    func restore(_ entry: TrashRecord) {
        restore([entry])
    }

    func restore(_ entries: [TrashRecord]) {
        change { store in
            var failures: [String] = []
            for entry in entries {
                do { try store.restore(entry) }
                catch { failures.append(entry.original.lastPathComponent + " · " + error.localizedDescription) }
            }
            return failures
        }
    }

    private func change(moving: [DiskItem] = [], _ perform: @escaping (TrashStore) throws -> [String]) {
        guard !busy, worker == nil else { return }
        busy = true
        let prior = Set(history.map(\.id))
        Task {
            defer { busy = false; space = DiskSpace() }
            do {
                let result = try await Task.detached(priority: .userInitiated) {
                    let store = try TrashStore()
                    let errors = try perform(store)
                    return (store.history, errors)
                }.value
                history = result.0
                let added = history.filter { !prior.contains($0.id) }
                if !added.isEmpty {
                    let moved = moving.filter { item in added.contains { $0.original.path == item.id } }
                    undoBatch = added
                    movedBytes = moved.reduce(0) { $0 + $1.bytes }
                    if var report { report.remove(moved); updateReport(report) }
                    for i in path.indices { path[i].scan.remove(moved) }
                    if var copies = duplicateReport {
                        copies.remove(moved)
                        let keepers = Set(copies.items.filter { $0.kind == .copy }.compactMap(\.keeper))
                        copies.items.removeAll { !keepers.contains($0.keeper ?? $0.url) }
                        duplicateReport = copies
                    }
                    selection.removeAll()
                } else if history.count < prior.count {
                    undoBatch.removeAll()
                    if report != nil {
                        busy = false
                        let destination = page
                        start()
                        if destination == .history { navigate(.history) }
                    }
                }
                if !result.1.isEmpty { error = result.1.joined(separator: "\n") }
            } catch { self.error = error.localizedDescription }
        }
    }
}

func reveal(_ url: URL) {
    NSWorkspace.shared.activateFileViewerSelecting([url])
}
