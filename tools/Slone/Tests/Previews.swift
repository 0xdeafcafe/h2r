import SwiftUI
import ScreenCaptureKit

@MainActor
@available(macOS 14.4, *)
func previews(_ directory: URL, root: URL) async throws {
    _ = NSApplication.shared
    NSApp.setActivationPolicy(.regular)

    NSApp.activate(ignoringOtherApps: true)
    let model = Model()
    func render<V: View>(_ view: V, _ name: String, _ dark: Bool, width: CGFloat, height: CGFloat? = nil) async throws {
        let host = NSHostingController(rootView: view)
        let window = NSWindow(contentViewController: host)
        window.styleMask = height == nil ? [.borderless] : [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView]
        window.title = model.page.title
        window.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        window.setContentSize(NSSize(width: width, height: height ?? host.view.fittingSize.height))
        window.center()
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        defer { window.orderOut(nil) }
        try await Task.sleep(for: .milliseconds(850))
        if height != nil {
            precondition(host.view.fittingSize.height <= window.frame.height, "Content clipped in " + name)
        }
        let visible = try await SCShareableContent.currentProcess
        guard let own = visible.windows.first(where: { $0.windowID == window.windowNumber &&
            $0.owningApplication?.processID == getpid() }) else { throw CocoaError(.fileReadNoPermission) }
        let filter = SCContentFilter(desktopIndependentWindow: own)
        let config = SCStreamConfiguration()
        config.width = Int(own.frame.width)
        config.height = Int(own.frame.height)
        config.ignoreShadowsSingleWindow = true
        config.showsCursor = false
        let image: CGImage
        do {
            image = try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: config)
        } catch let error as NSError where error.code == -3811 {
            // WindowServer may still be releasing the previous stream.
            try await Task.sleep(for: .seconds(1))
            image = try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: config)
        }
        let png = NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])!
        try png.write(to: directory.appendingPathComponent(name + ".png"))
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
        try await render(Dashboard(model: model), "Slone" + suffix, dark, width: 1050, height: 720)
        try await render(MenuPanel(model: model), "Menu" + suffix, dark, width: 355)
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
    try await render(Dashboard(model: model), "Review", false, width: 1050, height: 720)
    model.page = .overview
    model.report = nil
    try await render(Dashboard(model: model), "Welcome", false, width: 960, height: 670)
    print("PASS Light and dark windows, menu panels, selection and welcome")
}
