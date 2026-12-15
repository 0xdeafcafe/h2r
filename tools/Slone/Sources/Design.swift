import SwiftUI

let lagoon = Color(red: 0.03, green: 0.69, blue: 0.67)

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
        case .rust: "gearshape.2"
        case .go: "hare"
        case .rush: "bolt"
        case .ai: "sparkles"
        case .projects: "chevron.left.forwardslash.chevron.right"
        case .hidden: "terminal"
        case .library: "books.vertical"
        case .folder: "folder"
        }
    }

    var tint: Color {
        switch self {
        case .caches: ocean
        case .support: .indigo
        case .rust: .orange
        case .go: .cyan
        case .rush: .purple
        case .ai: .pink
        case .projects: lagoon
        case .hidden: .secondary
        case .library: .mint
        case .folder: ocean
        }
    }
}

extension Page {
    var symbol: String {
        switch self {
        case .overview: "circle.grid.2x2.fill"
        case .cleanup: "sparkles.rectangle.stack"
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
            buttonStyle(.glassProminent).controlSize(.large)
        } else {
            buttonStyle(.borderedProminent).controlSize(.large).buttonBorderShape(.capsule)
        }
    }

    @ViewBuilder func glass(_ radius: CGFloat = 18) -> some View {
        let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
        if #available(macOS 26, *) {
            background { Color.clear.glassEffect(.regular, in: shape) }
                .overlay(shape.strokeBorder(.primary.opacity(0.08)))
        } else {
            background(.regularMaterial, in: shape).overlay(shape.stroke(.white.opacity(0.18)))
        }
    }

    func tile(_ radius: CGFloat = 16) -> some View { modifier(Tile(radius: radius)) }

    func kicker() -> some View {
        font(.callout.weight(.medium)).foregroundStyle(.secondary)
    }
}

private struct Tile: ViewModifier {
    let radius: CGFloat
    @Environment(\.accessibilityReduceTransparency) var opaque
    @Environment(\.colorSchemeContrast) var contrast
    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
        return content.background(.background.opacity(opaque ? 1 : 0.65), in: shape)
            .overlay(shape.strokeBorder(.primary.opacity(contrast == .increased ? 0.35 : 0.075)))
    }
}


struct Brand: View {
    var body: some View {
        HStack(spacing: 8) {
            Mark().frame(width: 30, height: 30)
            Text("Slone").font(.system(size: 21, weight: .bold, design: .rounded)).tracking(-0.5)
        }
    }
}

struct Badge: View {
    let area: Area
    var body: some View {
        Image(systemName: area.symbol).font(.system(size: 15, weight: .medium))
            .foregroundStyle(area.tint).frame(width: 34, height: 34)
            .background(area.tint.opacity(0.12), in: RoundedRectangle(cornerRadius: 10))
    }
}

struct Atmosphere: View {
    @Environment(\.colorScheme) var scheme
    var body: some View {
        ZStack {
            (scheme == .dark ? Color(red: 0.066, green: 0.079, blue: 0.12) : Color(red: 0.953, green: 0.966, blue: 0.985))
            RadialGradient(colors: [lagoon.opacity(0.19), .clear], center: .topTrailing, startRadius: 0, endRadius: 440)
            RadialGradient(colors: [.indigo.opacity(0.15), .clear], center: .bottomLeading, startRadius: 0, endRadius: 460)
        }.ignoresSafeArea()
    }
}

struct Capacity: View {
    let space: DiskSpace
    var compact = false
    var reviewBytes: Int64?
    var review: () -> Void = {}
    @Environment(\.accessibilityReduceMotion) var reduceMotion
    var body: some View {
        HStack(spacing: 16) {
            VStack(alignment: .leading, spacing: compact ? 9 : 12) {
                Label(space.name, systemImage: "internaldrive").font(.callout.weight(.medium)).foregroundStyle(.secondary)
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text(space.total > 0 ? sizeText(space.free) : "—")
                        .font(.system(size: compact ? 30 : 39, weight: .semibold, design: .rounded)).tracking(-1)
                        .contentTransition(reduceMotion ? .identity : .numericText(value: Double(space.free)))
                    Text("free").foregroundStyle(.secondary).font(.title3)
                }.lineLimit(1).minimumScaleFactor(0.7)
                GeometryReader { geo in
                    let used = min(1, max(0, 1 - CGFloat(space.free) / CGFloat(max(space.total, 1))))
                    Capsule().fill(.primary.opacity(0.09)).overlay(alignment: .leading) {
                        Capsule().fill(LinearGradient(colors: [.indigo, ocean, .cyan, lagoon], startPoint: .leading, endPoint: .trailing))
                            .frame(width: geo.size.width * used)
                    }
                }.frame(height: 8)
                Text("\(sizeText(space.total - space.free)) used of \(sizeText(space.total))")
                    .font(.callout).foregroundStyle(.secondary)
            }
            if !compact {
                if let reviewBytes {
                    Divider().frame(height: 110).padding(.horizontal, 12)
                    VStack(alignment: .leading, spacing: 10) {
                        Text("Caches and builds").foregroundStyle(.secondary)
                        Text(sizeText(reviewBytes)).font(.system(size: 28, weight: .semibold, design: .rounded))
                        Button("Review cleanup", action: review).buttonBorderShape(.capsule)
                    }.frame(minWidth: 154, alignment: .leading)
                } else {
                    Mark().frame(width: 130, height: 130).rotationEffect(.degrees(-9)).padding(.horizontal, 22)
                }
            }
        }.padding(compact ? 17 : 20)
            .background(LinearGradient(colors: [.indigo.opacity(0.09), .cyan.opacity(0.15), .mint.opacity(0.14)], startPoint: .bottomLeading, endPoint: .topTrailing), in: RoundedRectangle(cornerRadius: 20))
            .tile(20)
            .animation(reduceMotion ? nil : .smooth(duration: 0.3), value: space.free)
    }
}

struct ScanButton: View {
    @ObservedObject var model: Model
    var body: some View {
        Button(action: model.start) {
            Label(model.report == nil ? "Scan Mac" : "Scan again", systemImage: "arrow.triangle.2.circlepath")
                .font(.body.weight(.medium)).padding(.horizontal, 5)
        }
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
                Text("\(progress.files.formatted()) files · \(sizeText(progress.bytes))").fontWeight(.medium)
                Text(shortPath(progress.path)).font(.caption).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
            }
            Spacer()
            Button("Stop", action: cancel).buttonStyle(.bordered)
        }.padding(14).glass()
    }
}
