import SwiftUI

struct Mark: View {
    var body: some View {
        Canvas { context, size in
            context.scaleBy(x: size.width / 100, y: size.height / 100)
            let colors = [Color(red: 0.13, green: 0.23, blue: 0.43),
                          Color(red: 0.22, green: 0.39, blue: 0.66),
                          Color(red: 0.36, green: 0.59, blue: 0.89)]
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
                layer.fill(path, with: .color(colors[index]))
                layer.stroke(path, with: .color(.white), lineWidth: 2)
            }
        }.aspectRatio(1, contentMode: .fit).accessibilityHidden(true)
    }
}
