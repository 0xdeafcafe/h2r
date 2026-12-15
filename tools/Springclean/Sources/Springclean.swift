import SwiftUI
import Combine
import ServiceManagement

#if !TESTING

@main
struct Springclean: App {
    @StateObject private var model = Model()
    @AppStorage("showFree") private var showFree = true
    private let clock = Timer.publish(every: 60, on: .main, in: .common).autoconnect()

    var body: some Scene {
        MenuBarExtra {
            MenuPanel(model: model)
                .onAppear { model.space = DiskSpace() }
        } label: {
            HStack(spacing: 4) {
                StatusIcon(scanning: model.progress != nil)
                if showFree && model.space.total > 0 {
                    Text("\(model.space.free / 1_000_000_000) GB").monospacedDigit()
                }
            }
            .accessibilityLabel("Springclean · \(sizeText(model.space.free)) free")
            .onReceive(clock) { _ in model.space = DiskSpace() }
        }.menuBarExtraStyle(.window)
        Window("Springclean", id: "dashboard") {
            Dashboard(model: model)
                .onAppear {
                    NSApp.setActivationPolicy(.regular)
                    NSApp.activate(ignoringOtherApps: true)
                }
                .onDisappear { NSApp.setActivationPolicy(.accessory) }
        }
        .defaultSize(width: 1050, height: 740)
        .windowResizability(.contentMinSize)
        .defaultLaunchBehavior(.presented)
    }
}
#endif

struct StatusIcon: View {
    let scanning: Bool
    @Environment(\.accessibilityReduceMotion) var reduceMotion
    var body: some View {
        let icon = Image(systemName: scanning ? "arrow.triangle.2.circlepath" : "square.3.layers.3d")
        if #available(macOS 15, *) {
            icon.symbolEffect(.rotate, isActive: scanning && !reduceMotion)
        } else { icon }
    }
}

struct MenuPanel: View {
    @ObservedObject var model: Model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openWindow) private var openWindow
    func open(_ destination: Page) {
        dismiss()
        model.navigate(destination)
        openWindow(id: "dashboard")
        NSApp.activate(ignoringOtherApps: true)
    }
    var body: some View {
        VStack(spacing: 16) {
            HStack {
                Text("Springclean").font(.headline)
                Spacer()
                Menu {
                    Button("Settings…") { open(.settings) }.keyboardShortcut(",")
                    Divider()
                    Button("Quit Springclean") { NSApp.terminate(nil) }.keyboardShortcut("q")
                } label: { Image(systemName: "ellipsis.circle") }
                    .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize().accessibilityLabel("Springclean menu")
            }.font(.title3).buttonStyle(.plain)
            Capacity(space: model.space, compact: true)
            Divider()
            if let progress = model.progress {
                Activity(progress: progress, cancel: model.cancel)
            } else if let report = model.report {
                VStack(spacing: 12) {
                    HStack {
                        Text("Largest categories").font(.callout).foregroundStyle(.secondary)
                        Spacer()
                        Text("Scanned \(report.date, style: .time)").font(.caption).foregroundStyle(.secondary)
                    }
                    ForEach(model.groups.filter { $0.size > 0 }.prefix(4), id: \.area) { area, size in
                        Button { open(.group(area)) } label: {
                            HStack {
                                Text(area.rawValue)
                                Spacer()
                                Text(sizeText(size)).monospacedDigit()
                                Image(systemName: "chevron.right").font(.caption).foregroundStyle(.tertiary)
                            }.contentShape(Rectangle())
                        }.buttonStyle(.plain)
                    }
                }
            } else {
                Text("Scan to see which folders use the most space.")
                    .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
            HStack {
                Button("Open Springclean") { open(.overview) }
                Spacer()
                ScanButton(model: model)
            }
        }.padding(16).frame(width: 340)
            .animation(reduceMotion ? nil : .easeInOut(duration: 0.18), value: model.progress != nil)
    }
}

struct Dashboard: View {
    @ObservedObject var model: Model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        NavigationSplitView {
            Sidebar(model: model)
                .navigationSplitViewColumnWidth(min: 186, ideal: 214, max: 285)
        } detail: {
            ZStack {
                detail
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                    .padding(.horizontal, 24).padding(.vertical, 16)
                    .id(model.page).transition(.opacity)
            }
            .animation(.easeOut(duration: 0.16), value: model.page)
            .navigationTitle(model.path.last?.url.lastPathComponent ?? model.page.title)
            .navigationSubtitle(subtitle)
            .toolbar {
                if !model.path.isEmpty {
                    ToolbarItem(placement: .navigation) {
                        Button { model.path.removeLast(); model.resetList() } label: { Label("Back", systemImage: "chevron.left") }
                            .keyboardShortcut("[", modifiers: .command).disabled(model.progress != nil)
                    }
                }
                ToolbarItem(placement: .primaryAction) {
                    if let progress = model.progress {
                        HStack(spacing: 8) {
                            ProgressView().controlSize(.small)
                            Text(progress.files.formatted() + " files").monospacedDigit()
                            Button("Stop", action: model.cancel)
                        }.help(shortPath(progress.path))
                    } else if model.page == .duplicates {
                        Button("Choose folder…", action: model.findCopies)
                    } else if model.page != .settings && model.page != .history {
                        Button(action: model.start) {
                            Label(model.report == nil ? "Scan Mac" : "Scan again", systemImage: "arrow.triangle.2.circlepath")
                        }.keyboardShortcut("r", modifiers: .command)
                    }
                }
            }
            .safeAreaInset(edge: .bottom) {
                if !model.undoBatch.isEmpty {
                    HStack(spacing: 12) {
                        Image(systemName: "checkmark.circle.fill").foregroundStyle(.green)
                        Text("Moved \(sizeText(model.movedBytes)) to Trash")
                        Button("Undo") { model.restore(model.undoBatch) }.keyboardShortcut("z", modifiers: .command)
                            .disabled(model.progress != nil)
                        Button { model.undoBatch = [] } label: { Image(systemName: "xmark.circle.fill") }
                            .buttonStyle(.plain).accessibilityLabel("Dismiss")
                    }.padding(12).floatingStatus().padding(.bottom, 12).transition(.opacity)
                }
            }
        }
        .frame(minWidth: 920, minHeight: 650)
        .disabled(model.busy)
        .overlay { if model.busy { ProgressView("Updating Trash…").padding(24).floatingStatus() } }
        .alert("Springclean needs attention", isPresented: Binding(get: { model.error != nil }, set: { if !$0 { model.error = nil } })) {
            Button("OK") { model.error = nil }
        } message: { Text(model.error ?? "") }
    }

    var subtitle: String {
        if let folder = model.path.last { return shortPath(folder.url.path) }
        if model.page == .settings || model.page == .history { return "" }
        if let progress = model.progress { return shortPath(progress.path) }
        if let report = model.page == .duplicates ? model.duplicateReport : model.report {
            return "\(report.files.formatted()) files · Scanned \(report.date.formatted(date: .abbreviated, time: .shortened))"
        }
        return "Local storage on this Mac"
    }

    @ViewBuilder var detail: some View {
        switch model.page {
        case .history: History(model: model).disabled(model.progress != nil)
        case .settings: Preferences(model: model)
        case .overview: Overview(model: model)
        default:
            GeometryReader { bounds in
                FileList(model: model)
                    .frame(width: bounds.size.width, height: bounds.size.height)
                    .id(model.path.last?.url)
                    .transition(reduceMotion ? .opacity : .opacity.combined(with: .offset(x: 8)))
            }
            .animation(.easeOut(duration: 0.16), value: model.path.last?.url)
            .searchable(text: $model.query, placement: .toolbar, prompt: "Name or path")
        }
    }
}

private struct Sidebar: View {
    @ObservedObject var model: Model
    func row(_ page: Page) -> some View {
        Label(page.title, systemImage: page.symbol).tag(page)
    }
    var body: some View {
        List(selection: Binding<Page?>(get: { model.page }, set: { if let page = $0 { model.navigate(page) } })) {
            row(.overview)
            row(.cleanup)
            row(.findings)
            row(.growth)
            row(.duplicates)
            if model.report != nil {
                Section("On this Mac") {
                    ForEach(model.groups, id: \.area) { group in row(.group(group.area)) }
                }
            }
            Section {
                row(.history)
                row(.settings)
            }
        }.listStyle(.sidebar)
    }
}

struct Overview: View {
    @ObservedObject var model: Model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                HStack(alignment: .center, spacing: 28) {
                    Capacity(space: model.space)
                    Divider()
                    VStack(alignment: .leading, spacing: 8) {
                        if let progress = model.progress {
                            Activity(progress: progress, cancel: model.cancel)
                        } else if model.report != nil {
                            Text("Caches and build output").font(.headline)
                            Text(sizeText(model.reviewBytes))
                                .font(.system(size: 28, weight: .medium, design: .serif))
                            Button("Review Files") { model.navigate(.cleanup) }
                                .disabled(model.candidates.isEmpty)
                        } else {
                            Text("Find large folders").font(.headline)
                            Text("Scan your Mac, then choose what to move to Trash.")
                                .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                            ScanButton(model: model)
                        }
                    }.frame(maxWidth: .infinity, alignment: .leading)
                }.frame(minHeight: 116).padding(.vertical, 4)
                if let report = model.report {
                    breakdown(report)
                } else {
                    scanScope
                }
            }
            .padding(.bottom, 12)
            .animation(reduceMotion ? nil : .easeInOut(duration: 0.16), value: model.report != nil)
        }
    }

    private func breakdown(_ report: Scan) -> some View {
        let groups = model.groups
        let largest = Dictionary(grouping: report.items, by: \.area)
            .compactMapValues { $0.max { $0.bytes < $1.bytes } }
        return VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text("Storage by category").font(.title3.weight(.semibold))
                Spacer()
                Text("\(sizeText(report.bytes)) scanned").foregroundStyle(.secondary)
            }.padding(.bottom, 16)
            HStack(spacing: 12) {
                Text("Category").frame(width: 154, alignment: .leading)
                Text("Largest item").frame(maxWidth: .infinity, alignment: .leading)
                Text("On disk").frame(width: 100, alignment: .trailing)
                Spacer().frame(width: 12)
            }.font(.callout).foregroundStyle(.secondary).padding(.horizontal, 12).padding(.bottom, 6)
            Divider()
            ForEach(groups, id: \.area) { area, bytes in
                CategoryRow(area: area, largest: largest[area], bytes: bytes) {
                    model.navigate(.group(area))
                }
                Divider()
            }
            if report.issues > 0 {
                Text("\(report.issues) entries couldn’t be read. Totals are partial. Check Privacy & Security in System Settings.")
                    .foregroundStyle(.secondary).padding(.top, 12)
            }
        }
    }

    private var scanScope: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("Included in this scan").font(.title3.weight(.semibold)).padding(.bottom, 12)
            Divider()
            scope("Library", "Caches, Application Support, logs and app containers")
            scope("Temporary files", "Scratch folders and files left behind by apps")
            scope("Hidden files", "Settings, tool data and local caches")
            scope("Home folders", "Large folders and folders with many items")
            scope("Workspaces", "Dependencies and build output")
            scope("Trash", "Items still taking up space on this Mac")
            Text("Scans stay on your Mac. macOS may ask for access to some folders.")
                .font(.callout).foregroundStyle(.secondary).padding(.top, 16)
        }
    }

    private func scope(_ name: String, _ detail: String) -> some View {
        HStack(spacing: 12) {
            Text(name).fontWeight(.medium).frame(width: 124, alignment: .leading)
            Text(detail).foregroundStyle(.secondary).frame(maxWidth: .infinity, alignment: .leading)
        }.padding(.horizontal, 12).frame(minHeight: 42)
            .overlay(alignment: .bottom) { Divider() }
    }
}

private struct CategoryRow: View {
    let area: Area
    let largest: DiskItem?
    let bytes: Int64
    let action: () -> Void
    @State private var hovered = false

    var body: some View {
        Button(action: action) {
            HStack(spacing: 12) {
                Text(area.rawValue).fontWeight(.medium).frame(width: 154, alignment: .leading)
                Text(largest?.name ?? "—")
                    .foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .help(largest.map { shortPath($0.id) } ?? "No items found")
                Text(sizeText(bytes)).monospacedDigit().frame(width: 100, alignment: .trailing)
                Image(systemName: "chevron.right").font(.caption).foregroundStyle(.tertiary).frame(width: 12)
            }
            .padding(.horizontal, 12).frame(height: 40)
            .background(hovered ? Color.primary.opacity(0.05) : .clear)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovered = $0 }
    }
}

private struct Preferences: View {
    @ObservedObject var model: Model
    @AppStorage("showFree") var showFree = true
    @State private var login = SMAppService.mainApp.status == .enabled
    var body: some View {
        Form {
            Section("Menu bar") {
                Toggle("Show free space beside the icon", isOn: $showFree)
                Toggle("Open Springclean at login", isOn: Binding(get: { login }, set: { enabled in
                    do {
                        if enabled { try SMAppService.mainApp.register() }
                        else { try SMAppService.mainApp.unregister() }
                        login = SMAppService.mainApp.status == .enabled
                        if enabled && !login { SMAppService.openSystemSettingsLoginItems() }
                    } catch { model.error = error.localizedDescription }
                }))
            }
            Section {
                ForEach(model.roots, id: \.self) { root in
                    HStack {
                        Label(shortPath(root), systemImage: "folder").lineLimit(1).truncationMode(.middle)
                        Spacer()
                        Button("Remove") { model.roots.removeAll { $0 == root } }
                    }
                }
                Button("Add workspace…") {
                    model.chooseFolder { url in
                        if !model.roots.contains(url.path) { model.roots.append(url.path) }
                    }
                }
            } header: {
                Text("Workspace folders")
            } footer: {
                Text("Springclean looks for build output in common project folders including ~/Source, ~/Developer and ~/Projects. Add other locations to the next scan.")
            }
            Section {
                HStack {
                    Text("Springclean  ·  0.1.0").foregroundStyle(.secondary)
                    Spacer()
                    Button("Quit Springclean") { NSApp.terminate(nil) }
                }
            }
        }.formStyle(.grouped).scrollContentBackground(.hidden)
    }
}
