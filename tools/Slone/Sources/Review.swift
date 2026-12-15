import SwiftUI

struct FileList: View {
    @ObservedObject var model: Model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var review = false
    @State private var sort = "Largest"
    @State private var filter = "All"
    var description: String {
        if let folder = model.path.last { return folder.kind.warning }
        switch model.page {
        case .cleanup: return "Review caches and build output. Close apps and stop builds before moving anything to Trash."
        case .group(let area): return area.detail
        case .growth: return "Locations that grew between your last two completed scans. New locations appear after a second scan."
        case .duplicates: return "Choose a folder to compare local files of 1 MB or more byte for byte. The first file in each group stays."
        default: return ""
        }
    }

    var filtered: [DiskItem] {
        let cutoff = Date().addingTimeInterval(-30 * 86400)
        let list = model.rows.filter { item in
            (model.query.isEmpty || item.id.localizedCaseInsensitiveContains(model.query) ||
             item.name.localizedCaseInsensitiveContains(model.query)) &&
            (filter == "All" || (filter == "Older than 30 days" ? item.date < cutoff : item.selectable))
        }
        if model.page == .duplicates || model.page == .growth { return list }
        if sort == "Oldest" { return list.sorted { $0.date < $1.date } }
        if sort == "Name" { return list.sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending } }
        return list
    }

    var body: some View {
        let rows = filtered
        let picked = model.selected
        VStack(alignment: .leading, spacing: 14) {
            Text(description).foregroundStyle(.secondary).lineLimit(3).layoutPriority(1)
            if model.page != .duplicates {
                HStack {
                    Picker("Show", selection: $filter) {
                        ForEach(["All", "Older than 30 days", "Can move to Trash"], id: \.self) { Text($0) }
                    }.frame(width: 200)
                    Spacer()
                    if model.page != .growth {
                        Picker("Sort", selection: $sort) {
                            ForEach(["Largest", "Oldest", "Name"], id: \.self) { Text($0) }
                        }.frame(width: 150)
                    }
                }
            }
            if rows.isEmpty {
                let pending = model.page == .duplicates ? model.duplicateReport == nil : model.report == nil
                ContentUnavailableView(pending ? (model.page == .duplicates ? "Choose a folder to begin" : "Scan your Mac to begin") : "No matching items",
                                       systemImage: model.page.symbol)
            } else {
                HStack {
                    Text(rows.count == 1 ? "1 item" : "\(rows.count.formatted()) items")
                    Spacer()
                    Text(sizeText(rows.reduce(0) { $0 + $1.bytes }))
                }.kicker().padding(.horizontal, 8)
                ScrollView {
                    LazyVStack(spacing: 0) {
                        ForEach(rows) { item in
                            FileRow(model: model, item: item)
                            if item.id != rows.last?.id { Divider().padding(.leading, 50) }
                        }
                    }
                }.clipShape(RoundedRectangle(cornerRadius: 16)).tile()
            }

            HStack {
                if picked.isEmpty {
                    Label("Select items to review", systemImage: "checkmark.circle").foregroundStyle(.secondary)
                } else {
                    Button("Clear") { model.selection.removeAll() }
                    Text("\(picked.count) selected · \(sizeText(picked.reduce(0) { $0 + $1.bytes }))")
                }
                Spacer()
                Button("Review selection") { review = true }.disabled(picked.isEmpty || model.progress != nil)
                    .primaryAction()
            }.padding(12).glass()
                .animation(reduceMotion ? nil : .easeOut(duration: 0.16), value: picked.count)
        }
        .onChange(of: model.path.last?.url) { _, _ in sort = "Largest"; filter = "All" }
        .sheet(isPresented: $review) { Review(model: model, picked: picked) }
    }
}

private struct FileRow: View {
    @ObservedObject var model: Model
    let item: DiskItem
    var body: some View {
        let selectable = item.selectable
        HStack(spacing: 12) {
            if selectable {
                Toggle("Select " + item.name, isOn: Binding(get: { model.selection.contains(item.id) }, set: {
                    if $0 { model.selection.insert(item.id) } else { model.selection.remove(item.id) }
                })).toggleStyle(.checkbox).labelsHidden()
            } else {
                Image(systemName: "lock").foregroundStyle(.tertiary).frame(width: 15).help("Inspection only")
            }
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 6) {
                    Text(item.name).fontWeight(.medium).lineLimit(1).truncationMode(.middle)
                    Text(item.issues > 0 ? "Partial" : item.keeper == item.url ? "Keep" : selectable ? item.kind.rawValue : "Inspect only")
                        .font(.caption.weight(.medium)).foregroundStyle(item.kind == .support ? Color.orange : .secondary)
                        .padding(.horizontal, 6).padding(.vertical, 2).background(.primary.opacity(0.055), in: Capsule())
                }
                Text(shortPath(item.id)).lineLimit(1).truncationMode(.middle).font(.caption).foregroundStyle(.secondary)
            }
            .help(item.id + "\n" + item.kind.warning)
            Spacer(minLength: 0)
            VStack(alignment: .trailing, spacing: 4) {
                Text(sizeText(item.bytes)).fontWeight(.medium).monospacedDigit()
                if model.page == .growth {
                    Text("+" + sizeText(model.delta(item))).font(.caption).foregroundStyle(.orange)
                } else {
                    Text(item.date.formatted(.relative(presentation: .named, unitsStyle: .abbreviated)))
                        .font(.caption).foregroundStyle(.secondary)
                }
            }.fixedSize()
            Button { reveal(item.url) } label: { Image(systemName: "folder") }.help("Show in Finder")
            if item.stamp.isDirectory {
                Button { model.explore(item) } label: { Image(systemName: "chevron.right").frame(width: 16) }
                    .help("Inspect contents")
            }
        }.buttonStyle(.borderless).padding(.horizontal, 15).padding(.vertical, 11)
            .background(model.selection.contains(item.id) ? Color.accentColor.opacity(0.08) : .clear)
            .contentShape(Rectangle()).onTapGesture(count: 2) { model.explore(item) }
    }
}

private struct Review: View {
    @ObservedObject var model: Model
    let picked: [DiskItem]
    @Environment(\.dismiss) var dismiss
    var body: some View {
        VStack(alignment: .leading, spacing: 15) {
            Text("Move \(picked.count) \(picked.count == 1 ? "item" : "items") (\(sizeText(picked.reduce(0) { $0 + $1.bytes }))) to Trash?").font(.title2.bold())
            Text("Close affected apps and stop builds first. Space becomes available after you empty Trash.").foregroundStyle(.secondary)
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    ForEach(picked) { item in
                        VStack(alignment: .leading, spacing: 6) {
                            HStack {
                                Text(item.name).fontWeight(.semibold)
                                Spacer()
                                Text(sizeText(item.bytes))
                            }
                            Text(item.id).font(.callout).textSelection(.enabled)
                            Text(item.kind.warning).foregroundStyle(item.kind == .support ? Color.orange : .secondary)
                            if item.shared > 0 { Text("Includes hard links. Removing this folder may free less space.").foregroundStyle(.secondary) }
                            if let keeper = item.keeper { Text("Keep " + keeper.path).foregroundStyle(.secondary) }
                        }.padding().tile()
                    }
                }
            }.frame(maxHeight: 340)
            HStack {
                Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
                Spacer()
                Button("Move to Trash", role: .destructive) { dismiss(); model.move(picked) }
                    .buttonStyle(.borderedProminent).tint(.red)
            }
        }.padding(24).frame(width: 550)
    }
}

struct History: View {
    @ObservedObject var model: Model
    var body: some View {
        if model.history.isEmpty {
            ContentUnavailableView("No items moved", systemImage: "clock.arrow.circlepath",
                                   description: Text("Items moved by Slone appear here for recovery."))
        } else {
            VStack(alignment: .leading, spacing: 16) {
                Text("Put items back while they’re still in Trash. Existing files are never overwritten.").foregroundStyle(.secondary)
                ScrollView {
                    LazyVStack {
                        ForEach(model.history) { record in
                            HStack {
                                VStack(alignment: .leading, spacing: 4) {
                                    Text(record.original.lastPathComponent).font(.headline)
                                    Text(shortPath(record.original.path)).lineLimit(1).truncationMode(.middle)
                                    Text(record.date.formatted()).font(.caption).foregroundStyle(.secondary)
                                }
                                Spacer()
                                Button("Put Back") { model.restore(record) }
                            }.padding().tile()
                        }
                    }
                }
            }
        }
    }
}
