import SwiftUI
import Combine
import ServiceManagement

#if !TESTING

@main
struct Slone: App {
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
            .accessibilityLabel("Slone · \(sizeText(model.space.free)) free")
            .onReceive(clock) { _ in model.space = DiskSpace() }
        }.menuBarExtraStyle(.window)
        Window("Slone", id: "dashboard") {
            Dashboard(model: model)
                .onAppear {
                    NSApp.setActivationPolicy(.regular)
                    NSApp.activate(ignoringOtherApps: true)
                }
                .onDisappear { NSApp.setActivationPolicy(.accessory) }
        }
        .defaultSize(width: 1050, height: 740)
        .windowResizability(.contentMinSize)
        .defaultLaunchBehavior(.suppressed)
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
                Brand()
                Spacer()
                Menu {
                    Button("Settings…") { open(.settings) }.keyboardShortcut(",")
                    Divider()
                    Button("Quit Slone") { NSApp.terminate(nil) }.keyboardShortcut("q")
                } label: { Image(systemName: "ellipsis.circle") }
                    .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize().accessibilityLabel("Slone menu")
            }.font(.title3).buttonStyle(.plain)
            Capacity(space: model.space, compact: true)
            if let progress = model.progress {
                Activity(progress: progress, cancel: model.cancel)
            } else if let report = model.report {
                VStack(spacing: 12) {
                    HStack {
                        Text("Largest categories").kicker()
                        Spacer()
                        Text("Scanned \(report.date, style: .time)").font(.caption).foregroundStyle(.secondary)
                    }
                    ForEach(model.groups.filter { $0.size > 0 }.prefix(4), id: \.area) { area, size in
                        Button { open(.group(area)) } label: {
                            HStack {
                                Image(systemName: area.symbol).foregroundStyle(area.tint).frame(width: 20)
                                Text(area.rawValue)
                                Spacer()
                                Text(sizeText(size)).monospacedDigit()
                                Image(systemName: "chevron.right").font(.caption).foregroundStyle(.tertiary)
                            }.contentShape(Rectangle())
                        }.buttonStyle(.plain)
                    }
                }
            } else {
                Text("Find caches, build output and agent data across your Mac. Nothing moves without your review.")
                    .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
            HStack {
                Button("Open Slone") { open(.overview) }.controlSize(.large).buttonBorderShape(.capsule)
                Spacer()
                ScanButton(model: model)
            }
        }.padding(18).frame(width: 355).background(.regularMaterial)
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
                Atmosphere()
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
                    }.padding(12).glass().padding(.bottom, 12).transition(.opacity)
                }
            }
        }
        .frame(minWidth: 920, minHeight: 650)
        .disabled(model.busy)
        .overlay { if model.busy { ProgressView("Updating Trash…").padding(24).glass() } }
        .alert("Slone needs attention", isPresented: Binding(get: { model.error != nil }, set: { if !$0 { model.error = nil } })) {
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
            row(.growth)
            row(.duplicates)
            Section("On this Mac") {
                ForEach([Area.caches, .support, .library, .hidden]) { row(.group($0)) }
            }
            Section("Developer") {
                ForEach([Area.rust, .go, .rush, .ai, .projects]) { row(.group($0)) }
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
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                Capacity(space: model.space, reviewBytes: model.report == nil ? nil : model.reviewBytes) { model.navigate(.cleanup) }
                if let report = model.report {
                    HStack(alignment: .firstTextBaseline) {
                        Text("Storage breakdown").font(.title2.bold())
                        Spacer()
                        Text("\(sizeText(report.bytes)) scanned").foregroundStyle(.secondary)
                    }
                    let groups = model.groups
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 195), spacing: 10)], spacing: 10) {
                        ForEach(groups, id: \.area) { area, bytes in
                            CategoryCard(area: area, bytes: bytes, total: report.bytes) {
                                model.navigate(.group(area))
                            }
                        }
                    }
                    if report.issues > 0 {
                        Label("\(report.issues) entries couldn’t be read. Totals are partial. Check Privacy & Security in System Settings if needed.", systemImage: "exclamationmark.triangle")
                            .foregroundStyle(.orange)
                    }
                    Text("Percentages show each category’s share of the scan. Shared files may free less space.")
                        .font(.callout).foregroundStyle(.secondary)
                } else {
                    HStack { Text("What Slone checks").font(.title2.bold()); Spacer(); ScanButton(model: model) }
                    VStack(spacing: 0) {
                        intro(.caches, "Apps and Library", "Caches, Application Support, logs and hidden settings")
                        Divider().padding(.leading, 68)
                        intro(.rust, "Developer tools", "Rust targets, Go modules, compiler caches and workspaces")
                        Divider().padding(.leading, 68)
                        intro(.ai, "AI and Rush", "Local models, agent worktrees, saved sessions and scratch files")
                    }.tile()
                    Label("Scans stay on your Mac. macOS may ask for folder access. You review every move to Trash.", systemImage: "lock")
                        .foregroundStyle(.secondary)
                }
            }.padding(.bottom, 10).animation(.easeInOut(duration: 0.18), value: model.report != nil)
        }.scrollIndicators(.hidden)
    }

    private func intro(_ area: Area, _ title: String, _ detail: String) -> some View {
        HStack(spacing: 15) {
            Badge(area: area)
            VStack(alignment: .leading, spacing: 4) {
                Text(title).font(.headline)
                Text(detail).foregroundStyle(.secondary)
            }
            Spacer()
        }.padding(18)
    }
}

private struct CategoryCard: View {
    let area: Area
    let bytes, total: Int64
    let action: () -> Void
    @State private var hovered = false
    @State private var visible = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    var body: some View {
        let fraction = Double(bytes) / Double(max(total, 1))
        Button(action: action) {
            VStack(spacing: 10) {
                HStack(spacing: 8) {
                    Image(systemName: area.symbol).foregroundStyle(area.tint).frame(width: 18)
                    Text(area.rawValue).fontWeight(.medium).lineLimit(1).minimumScaleFactor(0.85)
                    Spacer(minLength: 0)
                    Image(systemName: "chevron.right").font(.caption).foregroundStyle(.tertiary)
                }
                HStack(alignment: .firstTextBaseline) {
                    Text(sizeText(bytes)).font(.system(size: 21, weight: .semibold, design: .rounded))
                        .contentTransition(reduceMotion ? .identity : .numericText(value: Double(bytes)))
                    Spacer()
                    Text(fraction.formatted(.percent.precision(.fractionLength(0)))).foregroundStyle(.secondary)
                }
                GeometryReader { geo in
                    Capsule().fill(area.tint.opacity(0.12)).overlay(alignment: .leading) {
                        Capsule().fill(area.tint.gradient).frame(width: geo.size.width * (visible || reduceMotion ? fraction : 0))
                    }
                }.frame(height: 4)
            }
            .padding(14)
            .tile()
            .overlay(RoundedRectangle(cornerRadius: 16).strokeBorder(area.tint.opacity(hovered ? 0.6 : 0)))
            .contentShape(Rectangle())
        }.buttonStyle(.plain).onHover { hovered = $0 }
            .onAppear { visible = true }
            .animation(reduceMotion ? nil : .smooth(duration: 0.28), value: visible)
            .animation(reduceMotion ? nil : .easeOut(duration: 0.14), value: hovered)
            .animation(reduceMotion ? nil : .smooth(duration: 0.25), value: bytes)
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
                Toggle("Open Slone at login", isOn: Binding(get: { login }, set: { enabled in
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
                Text("Slone looks for build output in common project folders including ~/Source, ~/Developer and ~/Projects. Add other locations to the next scan.")
            }
            Section {
                HStack {
                    Text("Slone  ·  0.1.0").foregroundStyle(.secondary)
                    Spacer()
                    Button("Quit Slone") { NSApp.terminate(nil) }
                }
            }
        }.formStyle(.grouped).scrollContentBackground(.hidden)
    }
}
