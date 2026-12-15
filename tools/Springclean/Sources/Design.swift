import SwiftUI

func sizeText(_ n: Int64) -> String {
    n == 0 ? "0 KB" : ByteCountFormatter.string(fromByteCount: n, countStyle: .file)
}

func shortPath(_ path: String) -> String {
    (path as NSString).abbreviatingWithTildeInPath
}

extension Area {
    var symbol: String {
        switch self {
        case .caches: "externaldrive"
        case .support: "square.grid.2x2"
        case .temporary: "clock"
        case .personal: "house"
        case .trash: "trash"
        case .projects: "chevron.left.forwardslash.chevron.right"
        case .hidden: "doc.text"
        case .library: "books.vertical"
        case .folder: "folder"
        }
    }
}

extension Page {
    var symbol: String {
        switch self {
        case .overview: "internaldrive"
        case .cleanup: "trash"
        case .findings: "magnifyingglass"
        case .group(let area): area.symbol
        case .growth: "chart.line.uptrend.xyaxis"
        case .duplicates: "square.on.square"
        case .history: "clock.arrow.circlepath"
        case .settings: "gearshape"
        }
    }
}

extension View {
    @ViewBuilder func primaryAction() -> some View {
        if #available(macOS 26, *) {
            buttonStyle(.glassProminent)
        } else {
            buttonStyle(.borderedProminent)
        }
    }

    @ViewBuilder func floatingStatus() -> some View {
        if #available(macOS 26, *) {
            glassEffect(.regular, in: .rect(cornerRadius: 12))
        } else {
            background(.regularMaterial, in: RoundedRectangle(cornerRadius: 12))
        }
    }
}

struct Capacity: View {
    let space: DiskSpace
    var compact = false

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(space.name).font(.headline).lineLimit(1).truncationMode(.middle)
            if space.total > 0 {
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text(sizeText(space.free))
                        .font(.system(size: compact ? 26 : 34, weight: .medium, design: .serif))
                    Text("available").foregroundStyle(.secondary)
                }.lineLimit(1).minimumScaleFactor(0.8)
                ProgressView(value: Double(max(0, space.total - space.free)), total: Double(space.total))
                    .progressViewStyle(.linear).tint(.secondary)
                    .accessibilityLabel("Storage used")
                Text("\(sizeText(space.total - space.free)) used of \(sizeText(space.total))")
                    .font(.callout).foregroundStyle(.secondary)
            } else {
                Text("Storage information unavailable").foregroundStyle(.secondary)
            }
        }
    }
}

struct ScanButton: View {
    @ObservedObject var model: Model
    var body: some View {
        Button(model.report == nil ? "Scan Mac" : "Scan Again", action: model.start)
            .primaryAction()
            .disabled(model.busy || model.progress != nil)
    }
}

struct Activity: View {
    let progress: ScanStatus
    let cancel: () -> Void
    var body: some View {
        HStack(spacing: 12) {
            ProgressView().controlSize(.small)
            VStack(alignment: .leading, spacing: 4) {
                Text("\(progress.files.formatted()) files · \(sizeText(progress.bytes))").monospacedDigit()
                Text(shortPath(progress.path)).font(.caption).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
            }
            Spacer()
            Button("Stop", action: cancel)
        }
    }
}
