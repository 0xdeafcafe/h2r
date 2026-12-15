import SwiftUI

let ocean = Color(red: 0.06, green: 0.45, blue: 0.91)
// Three separate, translucent sheets share the same perspective and edge light.
struct Mark: View {
    var body: some View {
        Canvas { context, size in
            context.scaleBy(x: size.width / 100, y: size.height / 100)
            let colors: [[Color]] = [
                [.indigo, Color(red: 0.16, green: 0.20, blue: 0.74), .purple],
                [.cyan, ocean, .indigo],
                [.white, .mint, .cyan, ocean]
            ]
            for index in 0..<3 {
                var layer = context
                layer.translateBy(x: 0, y: CGFloat(2 - index) * 17)
                var path = Path()
                path.move(to: CGPoint(x: 7, y: 26))
                path.addLine(to: CGPoint(x: 41, y: 8))
                path.addQuadCurve(to: CGPoint(x: 59, y: 8), control: CGPoint(x: 50, y: 3))
                path.addLine(to: CGPoint(x: 93, y: 26))
                path.addCurve(to: CGPoint(x: 93, y: 38), control1: CGPoint(x: 100, y: 30), control2: CGPoint(x: 100, y: 34))
                path.addLine(to: CGPoint(x: 59, y: 56))
                path.addQuadCurve(to: CGPoint(x: 41, y: 56), control: CGPoint(x: 50, y: 61))
                path.addLine(to: CGPoint(x: 7, y: 38))
                path.addCurve(to: CGPoint(x: 7, y: 26), control1: CGPoint(x: 0, y: 34), control2: CGPoint(x: 0, y: 30))
                path.closeSubpath()
                layer.addFilter(.shadow(color: .indigo.opacity(0.22), radius: 4, y: 5))
                layer.fill(path, with: .linearGradient(Gradient(colors: colors[index]), startPoint: .init(x: 18, y: 6), endPoint: .init(x: 75, y: 63)))
                layer.stroke(path, with: .linearGradient(Gradient(colors: [.white.opacity(0.95), .white.opacity(0.22), .white.opacity(0.8)]), startPoint: .zero, endPoint: .init(x: 70, y: 40)), lineWidth: 1.3)
            }
        }.aspectRatio(1, contentMode: .fit).accessibilityHidden(true)
    }
}
