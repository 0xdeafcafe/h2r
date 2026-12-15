import SwiftUI

// Layout tests must never order a window on screen or activate the test process.
@MainActor
func checkLayouts(root: URL) throws {
    _ = NSApplication.shared
    let model = Model()
    func check<V: View>(_ view: V, _ name: String, _ dark: Bool, width: CGFloat, height: CGFloat? = nil) {
        let host = NSHostingView(rootView: view.environment(\.colorScheme, dark ? .dark : .light))
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: width, height: height ?? host.fittingSize.height),
                              styleMask: [.borderless], backing: .buffered, defer: true)
        window.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        window.contentView = host
        host.layoutSubtreeIfNeeded()
        precondition(!window.isVisible && host.fittingSize.height <= window.frame.height + 1,
                     "Content clipped in " + name)
    }
    model.space.name = "Macintosh HD"
    model.space.total = 1_000_000_000_000
    model.space.free = 168_440_000_000
    var report = Scan()
    report.files = 1_814_083
    for (i, area) in Area.allCases.dropLast().enumerated() {
        let url = root.appendingPathComponent(area.rawValue)
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: false)
        var item = try DiskItem(url: url)
        item.area = area
        item.bytes = [18, 30, 86, 12, 21, 64, 42, 4, 9][i] * 1_000_000_000
        report.items.append(item)
    }
    report.finish()
    model.updateReport(report)
    model.candidates = report.items.filter { [.caches, .rust, .go].contains($0.area) }
    for dark in [false, true] {
        let suffix = dark ? "-dark" : "-light"
        check(Dashboard(model: model), "Slone" + suffix, dark, width: 1050, height: 720)
        check(MenuPanel(model: model), "Menu" + suffix, dark, width: 355)
    }
    report.items = [
        DiskItem(previewPath: "Source/Orbit/target", kind: .build, bytes: 42_000_000_000, days: 16),
        DiskItem(previewPath: ".cargo/registry/src", kind: .cache, bytes: 17_000_000_000, days: 5),
        DiskItem(previewPath: ".rustup/toolchains/stable-aarch64-apple-darwin", kind: .locked, bytes: 13_000_000_000, days: 3),
        DiskItem(previewPath: "Developer/Waypoint/target", kind: .build, bytes: 9_000_000_000, days: 54),
        DiskItem(previewPath: ".cargo/registry/cache", kind: .cache, bytes: 4_500_000_000, days: 2),
        DiskItem(previewPath: ".rustup/downloads", kind: .cache, bytes: 500_000_000, days: 1)
    ]
    report.items[0].label = "Orbit · target"
    report.items[3].label = "Waypoint · target"
    model.updateReport(report)
    model.selection = [report.items[3].id]
    model.page = .group(.rust)
    check(Dashboard(model: model), "Review", false, width: 1050, height: 720)
    model.page = .overview
    model.report = nil
    check(Dashboard(model: model), "Welcome", false, width: 960, height: 670)
    print("PASS Light and dark windows, menu panels, selection and welcome")
}
