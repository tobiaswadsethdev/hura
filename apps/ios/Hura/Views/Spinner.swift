import SwiftUI

/// An agent at work, T3 Code's way, as the desktop draws it (`Working` in
/// `apps/desktop/src/icons.tsx`): lucide's `LoaderCircle`, an arc of a circle
/// with a gap at the top right, turning once a second, in the working blue.
/// Anything else waiting is a `Sprout`, below. Drawn in the foreground style,
/// so it takes the colour of where it is, and still for someone who asked for
/// less motion.
struct Spinner: View {
    var size: CGFloat = 14
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        TimelineView(.animation(paused: reduceMotion)) { context in
            let turn = context.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 1)
            LoaderCircle()
                .stroke(style: StrokeStyle(lineWidth: max(1.25, size * 1.75 / 14), lineCap: .round))
                .rotationEffect(.degrees(reduceMotion ? 0 : turn * 360))
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}

/// Lucide's `loader-circle`: `M21 12a9 9 0 1 1-6.219-8.56` in its 24-unit box,
/// a circle of radius 9 from three o'clock round to just short of one.
private struct LoaderCircle: Shape {
    func path(in rect: CGRect) -> Path {
        let scale = min(rect.width, rect.height) / 24
        let center = CGPoint(x: rect.midX, y: rect.midY)
        var p = Path()
        // From 0° (three o'clock) clockwise in screen terms to the end point
        // (14.781, 3.44), which is -72° from the centre.
        p.addArc(center: center, radius: 9 * scale, startAngle: .degrees(0), endAngle: .degrees(-72), clockwise: false)
        return p
    }
}

extension View {
    /// A running tool call's label, swept by a light, T3 Code's
    /// `live-tool-shine` as the desktop has it: the dim text with a band of
    /// the full one passing across it every 2.2 seconds, in place of a
    /// spinner beside it.
    func shine(_ on: Bool = true) -> some View {
        modifier(Shine(on: on))
    }
}

private struct Shine: ViewModifier {
    let on: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func body(content: Content) -> some View {
        if on && !reduceMotion {
            content
                .foregroundStyle(Color.dim)
                .overlay {
                    TimelineView(.animation) { context in
                        let t = context.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 2.2) / 2.2
                        GeometryReader { g in
                            let band: CGFloat = 72
                            LinearGradient(colors: [.clear, Color.ink, .clear], startPoint: .leading, endPoint: .trailing)
                                .frame(width: band)
                                .offset(x: -band + (g.size.width + band * 2) * t)
                        }
                    }
                    .mask(content)
                    .allowsHitTesting(false)
                }
        } else {
            content
        }
    }
}

/// Something being fetched, made or saved: a seedling coming up out of the
/// soil -- the stem, then a leaf each side -- swaying once and going again,
/// every 2.6 seconds, as the desktop's `Sprout` in `apps/desktop/src/icons.tsx`
/// draws it. The neutral wait, as against `Spinner`, which an agent at work
/// wears in the working blue. Drawn in the foreground style, and still and
/// fully grown for someone who asked for less motion.
struct Sprout: View {
    var size: CGFloat = 14
    /// A section of a screen still being read: a row of a form or a list, a
    /// diff under its file's name.
    static let section: CGFloat = 22
    /// The whole screen still being read. Large because it has the screen to
    /// itself, and a fourteen-point mark in the middle of a phone reads as a
    /// speck rather than as a wait.
    static let screen: CGFloat = 40
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        TimelineView(.animation(paused: reduceMotion)) { context in
            let t = reduceMotion ? 0.5 : context.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 2.6) / 2.6
            Canvas { g, box in
                Self.draw(&g, in: box, at: t)
            }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }

    /// The drawing at `t` through a cycle, in lucide's 24-unit box like the
    /// desktop's SVG, so the two read as one mark.
    private static func draw(_ g: inout GraphicsContext, in box: CGSize, at t: Double) {
        let k = min(box.width, box.height) / 24
        g.scaleBy(x: k, y: k)
        // Two units of the box up to twenty points, and no heavier past it, so
        // a large one is the same mark drawn bigger rather than a bold one.
        let line = StrokeStyle(lineWidth: 2 * min(1, 20 / (24 * k)), lineCap: .round, lineJoin: .round)

        var soil = Path()
        soil.move(to: CGPoint(x: 6, y: 21))
        soil.addLine(to: CGPoint(x: 18, y: 21))
        g.stroke(soil, with: .foreground, style: line)

        // The plant sways about its root and fades out at the end, as one
        // layer, so a leaf's outline does not show through its fill.
        let (sway, alpha) = swayAt(t)
        g.opacity = alpha
        g.drawLayer { plant in
            plant.translateBy(x: 12, y: 21)
            plant.rotate(by: .degrees(sway))
            plant.translateBy(x: -12, y: -21)
            drawPlant(&plant, at: t, style: line)
        }
    }

    private static func drawPlant(_ plant: inout GraphicsContext, at t: Double, style line: StrokeStyle) {
        var stem = Path()
        stem.move(to: CGPoint(x: 12, y: 21))
        stem.addCurve(to: CGPoint(x: 12, y: 11), control1: CGPoint(x: 12, y: 17.5), control2: CGPoint(x: 12.6, y: 14.5))
        let grown = easeOut(phase(t, 0, 0.30))
        if grown > 0 { plant.stroke(stem.trimmedPath(from: 0, to: grown), with: .foreground, style: line) }

        var left = Path()
        left.move(to: CGPoint(x: 12, y: 13.5))
        left.addCurve(to: CGPoint(x: 4.5, y: 8.8), control1: CGPoint(x: 11, y: 10), control2: CGPoint(x: 8.5, y: 8.5))
        left.addCurve(to: CGPoint(x: 12, y: 13.5), control1: CGPoint(x: 5.1, y: 12.4), control2: CGPoint(x: 7.9, y: 14))
        leaf(&plant, left, from: CGPoint(x: 12, y: 13.5), open: easeOut(phase(t, 0.22, 0.44)), turn: 35, style: line)

        var right = Path()
        right.move(to: CGPoint(x: 12, y: 11))
        right.addCurve(to: CGPoint(x: 19, y: 5.2), control1: CGPoint(x: 12.4, y: 7.4), control2: CGPoint(x: 14.8, y: 5.4))
        right.addCurve(to: CGPoint(x: 12, y: 11), control1: CGPoint(x: 18.8, y: 8.9), control2: CGPoint(x: 16.3, y: 11.1))
        leaf(&plant, right, from: CGPoint(x: 12, y: 11), open: easeOut(phase(t, 0.32, 0.54)), turn: -35, style: line)
    }

    /// A leaf opening from where it joins the stem: scaled up from nothing
    /// and turned out from upright.
    private static func leaf(_ g: inout GraphicsContext, _ path: Path, from joint: CGPoint, open: Double, turn: Double, style: StrokeStyle) {
        guard open > 0 else { return }
        var l = g
        l.translateBy(x: joint.x, y: joint.y)
        l.rotate(by: .degrees(turn * (1 - open)))
        l.scaleBy(x: open, y: open)
        l.translateBy(x: -joint.x, y: -joint.y)
        l.fill(path, with: .foreground)
        l.stroke(path, with: .foreground, style: style)
    }

    /// Still until it has grown, then left, right, and back as it fades.
    private static func swayAt(_ t: Double) -> (Double, Double) {
        switch t {
        case ..<0.52: return (0, 1)
        case ..<0.66: return (-5 * easeInOut(phase(t, 0.52, 0.66)), 1)
        case ..<0.80: return (-5 + 9 * easeInOut(phase(t, 0.66, 0.80)), 1)
        case ..<0.94: let p = easeInOut(phase(t, 0.80, 0.94)); return (4 * (1 - p), 1 - p)
        default: return (0, 0)
        }
    }

    private static func phase(_ t: Double, _ from: Double, _ to: Double) -> Double {
        min(1, max(0, (t - from) / (to - from)))
    }
    private static func easeOut(_ p: Double) -> Double { 1 - (1 - p) * (1 - p) }
    private static func easeInOut(_ p: Double) -> Double { p < 0.5 ? 2 * p * p : 1 - pow(-2 * p + 2, 2) / 2 }
}
