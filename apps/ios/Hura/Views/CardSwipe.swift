import SwiftUI
import UIKit

/// One button a card shows when it is swiped aside.
struct CardAction: Identifiable {
    let label: String
    let systemImage: String
    var tint: Color = .accentColor
    let run: () -> Void

    var id: String { label }
}

extension View {
    /// Swipe actions as iOS 26's Messages draws them: the row lifts into a
    /// rounded card that follows the finger, and the actions are circles of
    /// their colour with a glyph, the first at the screen's edge, each
    /// growing from a dot as its room is uncovered. A full swipe stretches
    /// the first into a capsule across the whole gap, the rest folding away,
    /// and runs it when let go, unless `fullSwipe` is off for an action that
    /// should not happen by accident. `radius` is the lifted card's.
    func cardSwipe(leading: [CardAction] = [], trailing: [CardAction] = [],
                   fullSwipe: Bool = true, radius: CGFloat = 20) -> some View {
        modifier(CardSwipe(leading: leading, trailing: trailing, fullSwipe: fullSwipe, radius: radius))
    }
}

/// Which card is swiped open: one at a time, as in the system's lists.
@MainActor @Observable private final class OpenCard {
    static let shared = OpenCard()
    var id: UUID?
}

private struct CardSwipe: ViewModifier {
    let leading: [CardAction]
    let trailing: [CardAction]
    let fullSwipe: Bool
    let radius: CGFloat

    @State private var id = UUID()
    @State private var offset: CGFloat = 0
    /// Where the drag began from: 0, or open on one side.
    @State private var start: CGFloat = 0
    /// Decided on the first movement, so a scroll that wanders sideways
    /// stays a scroll.
    @State private var horizontal: Bool?
    @State private var size: CGSize = .zero
    @State private var armed = false
    /// A finger on it: the row follows it exactly. Off it, every move of
    /// the row -- back home, open, closed by another -- is a spring, set on
    /// the view rather than by `withAnimation`, which a change made from the
    /// UIKit pan's callback did not carry: the row landed at once while the
    /// buttons behind it were still moving.
    @State private var dragging = false

    /// A circle, at most; a short row takes a smaller one.
    private static let circle: CGFloat = 44
    private static let gap: CGFloat = 8
    /// Between the outermost circle and the screen's edge.
    private static let margin: CGFloat = 10

    private var diameter: CGFloat { min(Self.circle, max(size.height - 12, 28)) }

    /// How far a side opens to show its circles.
    private func reveal(_ count: Int) -> CGFloat {
        count == 0 ? 0 : CGFloat(count) * (diameter + Self.gap) + Self.margin
    }

    /// Past this the first action runs when let go.
    private var fullAt: CGFloat { max(size.width * 0.5, reveal(2) + 40) }

    func body(content: Content) -> some View {
        // The row lifts into a card in the first few points of the swipe,
        // and goes back to the canvas as it closes.
        let lift = min(abs(offset) / 24, 1)
        content
            .background {
                RoundedRectangle(cornerRadius: radius, style: .continuous)
                    .fill(Color.surface2)
                    .opacity(lift)
            }
            .background {
                GeometryReader { g in
                    Color.clear
                        .onAppear { size = g.size }
                        .onChange(of: g.size) { _, s in size = s }
                }
            }
            .overlay {
                // Open, a tap on the card puts it back rather than opening it.
                if offset != 0 {
                    Color.clear.contentShape(Rectangle()).onTapGesture { close() }
                }
            }
            .offset(x: offset)
            .background(alignment: .leading) { buttons(leading, edge: .leading) }
            .background(alignment: .trailing) { buttons(trailing, edge: .trailing) }
            .animation(dragging ? nil : .snappy(duration: 0.28), value: offset)
            .modifier(Pan(changed: dragged, ended: letGo, legacy: drag))
            .sensoryFeedback(.impact(weight: .medium), trigger: armed) { _, now in now }
            .onChange(of: OpenCard.shared.id) { _, open in
                if open != id, offset != 0 { close() }
            }
            .onDisappear {
                offset = 0
                start = 0
            }
            .accessibilityActions {
                ForEach(leading + trailing) { a in
                    Button(a.label, action: a.run)
                }
            }
    }

    @ViewBuilder
    private func buttons(_ actions: [CardAction], edge: HorizontalEdge) -> some View {
        if !actions.isEmpty {
            let shown = edge == .leading ? max(offset, 0) : max(-offset, 0)
            let full = armed && (edge == .leading ? offset > 0 : offset < 0)
            let d = diameter
            // Past where the side rests open, the edge action stretches by
            // as much again, the others riding inward beside it, so the gap
            // is always filled, as Messages' is.
            let extra = max(shown - reveal(actions.count), 0)
            let outward: Alignment = edge == .leading ? .leading : .trailing
            ZStack(alignment: outward) {
                ForEach(Array(actions.enumerated()), id: \.element.id) { i, a in
                    // From the screen's edge to where this one starts.
                    let start = Self.margin + (i == 0 ? 0 : CGFloat(i) * (d + Self.gap) + extra)
                    // As wide as the room it has uncovered, up to a circle:
                    // it grows from nothing inside the gap, never under the
                    // row.
                    let room = min(max(shown - Self.gap - start, 0), d)
                    let width = full
                        ? (i == 0 ? max(shown - Self.margin - Self.gap, d) : 0)
                        : (i == 0 ? room + extra : room)
                    let height = full ? (i == 0 ? d : 0) : room
                    Button {
                        close()
                        a.run()
                    } label: {
                        Image(systemName: a.systemImage)
                            .font(.system(size: max(height, 1) * 0.4, weight: .semibold))
                            // The canvas's colour: dark on Grove's light
                            // tints in dark mode, light on its deep ones in
                            // light mode, where white was faint on the greens.
                            .foregroundStyle(Color.canvas)
                            .opacity(height > d * 0.5 ? 1 : 0)
                            .frame(width: height, height: height)
                            // Stretched, the glyph rides the capsule's end
                            // nearest the row.
                            .frame(width: width, height: height, alignment: edge == .leading ? .trailing : .leading)
                            .background(a.tint, in: Capsule())
                            .contentShape(Capsule())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(a.label)
                    .padding(edge == .leading ? .leading : .trailing, full && i != 0 ? Self.margin : start)
                }
            }
            .frame(width: max(shown, 0), height: size.height, alignment: outward)
            .clipped()
            .animation(.spring(response: 0.3, dampingFraction: 0.8), value: full)
        }
    }

    /// Before iOS 18 a drag on the row and the list's scroll both run; from
    /// 18 a SwiftUI drag anywhere on a row takes the touch from the list, so
    /// the row could no longer be scrolled by, and a UIKit pan that only
    /// begins sideways does it instead (see `Pan`).
    private var drag: some Gesture {
        DragGesture(minimumDistance: 14)
            .onChanged { v in
                if horizontal == nil {
                    horizontal = abs(v.translation.width) > abs(v.translation.height) * 1.2
                }
                guard horizontal == true else { return }
                dragged(v.translation.width)
            }
            .onEnded { v in
                defer { horizontal = nil }
                guard horizontal == true else { return }
                letGo(v.predictedEndTranslation.width)
            }
    }

    private func dragged(_ width: CGFloat) {
        dragging = true
        if OpenCard.shared.id != id { OpenCard.shared.id = id }
        var x = start + width
        if x > 0, leading.isEmpty { x = 0 }
        if x < 0, trailing.isEmpty { x = 0 }
        // Past what the buttons need it drags heavier, unless a full swipe is
        // what is being asked for.
        let limit = reveal(x > 0 ? leading.count : trailing.count)
        if !fullSwipe, abs(x) > limit {
            let over = abs(x) - limit
            x = (limit + over * 0.25) * (x > 0 ? 1 : -1)
        }
        offset = x
        armed = fullSwipe && abs(x) > fullAt
    }

    private func letGo(_ predicted: CGFloat) {
        let side = offset > 0 ? leading : trailing
        if armed, let first = side.first {
            armed = false
            start = 0
            if OpenCard.shared.id == id { OpenCard.shared.id = nil }
            dragging = false
            offset = 0
            // Once the row is home, so a dialog does not open over it moving.
            Task { @MainActor in
                try? await Task.sleep(for: .milliseconds(280))
                first.run()
            }
            return
        }
        let flung = start + predicted
        let limit = reveal(side.count)
        let open = !side.isEmpty && abs(flung) > limit / 2 && (flung > 0) == (offset > 0)
        dragging = false
        withAnimation(.snappy(duration: 0.25)) {
            offset = open ? limit * (offset > 0 ? 1 : -1) : 0
        }
        start = offset
        if !open, OpenCard.shared.id == id { OpenCard.shared.id = nil }
    }

    private func close() {
        armed = false
        dragging = false
        withAnimation(.snappy(duration: 0.25)) { offset = 0 }
        start = 0
        if OpenCard.shared.id == id { OpenCard.shared.id = nil }
    }
}

/// The sideways drag, by whichever recogniser leaves the list its scroll.
private struct Pan<G: Gesture>: ViewModifier {
    let changed: (CGFloat) -> Void
    /// Where it would come to rest, from how fast it was going.
    let ended: (CGFloat) -> Void
    let legacy: G

    func body(content: Content) -> some View {
        if #available(iOS 18.0, *) {
            content.gesture(SidewaysPan(changed: changed, ended: ended))
        } else {
            content.simultaneousGesture(legacy)
        }
    }
}

/// A pan that only begins when the finger moves more across than down, so
/// any other drag is the list's to scroll with.
@available(iOS 18.0, *)
private struct SidewaysPan: UIGestureRecognizerRepresentable {
    let changed: (CGFloat) -> Void
    let ended: (CGFloat) -> Void

    func makeCoordinator(converter: CoordinateSpaceConverter) -> Coordinator { Coordinator() }

    func makeUIGestureRecognizer(context: Context) -> UIPanGestureRecognizer {
        let pan = UIPanGestureRecognizer()
        pan.delegate = context.coordinator
        return pan
    }

    func handleUIGestureRecognizerAction(_ pan: UIPanGestureRecognizer, context: Context) {
        let x = pan.translation(in: pan.view).x
        switch pan.state {
        case .began, .changed:
            changed(x)
        case .ended, .cancelled, .failed:
            // The same projection as `DragGesture`'s predicted end.
            ended(x + pan.velocity(in: pan.view).x * 0.2)
        default:
            break
        }
    }

    final class Coordinator: NSObject, UIGestureRecognizerDelegate {
        func gestureRecognizerShouldBegin(_ g: UIGestureRecognizer) -> Bool {
            guard let pan = g as? UIPanGestureRecognizer else { return false }
            let v = pan.velocity(in: pan.view)
            return abs(v.x) > abs(v.y) * 1.2
        }
    }
}
