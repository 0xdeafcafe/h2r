import SwiftUI

@main
struct Icon {
    @MainActor static func main() throws {
        let folder = URL(fileURLWithPath: CommandLine.arguments[1])
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let icon = ZStack {
            RoundedRectangle(cornerRadius: 185, style: .continuous)
                .fill(LinearGradient(colors: [.white, Color(red: 0.79, green: 0.92, blue: 1), .white],
                                     startPoint: .topLeading, endPoint: .bottomTrailing))
                .frame(width: 825, height: 825)
                .shadow(color: .black.opacity(0.18), radius: 16, y: 13)
            Mark().frame(width: 708, height: 708).offset(y: 8)
        }.frame(width: 1024, height: 1024)
        for size in [16, 32, 128, 256, 512] {
            for factor in [1, 2] {
                let renderer = ImageRenderer(content: icon)
                renderer.scale = CGFloat(size * factor) / 1024
                guard let image = renderer.cgImage else { throw CocoaError(.fileWriteUnknown) }
                let bitmap = NSBitmapImageRep(cgImage: image)
                let file = "icon_\(size)x\(size)" + (factor == 2 ? "@2x" : "") + ".png"
                try bitmap.representation(using: .png, properties: [:])!.write(to: folder.appendingPathComponent(file))
            }
        }
    }
}
