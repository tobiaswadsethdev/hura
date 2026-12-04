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
    /// Swipe actions in the card's own shape. The system's are full-height
    /// slabs against the screen's edge, which on a list of inset, rounded
    /// cards stick out past the card above and below and leave a strip of
    /// canvas between the card and the first button. These are cards
    /// themselves: the row's height, its radius, beside it with the same gap
    /// the cards have between them, in a tint of their colour.
    ///
    /// A full swipe runs the first action on that edge, as the system's does,
    /// unless `fullSwipe` is off for an action that should not happen by
    /// accident.
    func cardSwipe(leading: [CardAction] = [], trailing: [CardAction] = [],
                   fullSwipe: Bool = true, radius: CGFloat = Radius.card) -> some View {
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

    private static let width: CGFloat = 68
    private static let gap: CGFloat = 6

    private func reveal(_ count: Int) -> CGFloat {
        CGFloat(count) * (Self.width + Self.gap)
    }

    /// Past this the first action runs when let go.
    private var fullAt: CGFloat { max(size.width * 0.6, reveal(2) + 40) }

    func body(content: Content) -> some View {
        content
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
            // Short rows, a queued session or a shelf's, have room for the
            // symbol alone.
            let roomy = size.height >= 52
            // Each button keeps a gap on the card's side of it. Past what they
            // need the first takes the extra, so it grows with the finger
            // rather than sit still and then leap; in a full swipe it takes
            // the whole way and the rest, gaps and all, fold to nothing, so
            // the row is never wider than what is shown and nothing is cut.
            let first = max(shown - reveal(actions.count) + Self.width, Self.width)
            HStack(spacing: 0) {
                ForEach(Array(actions.enumerated()), id: \.element.id) { i, a in
                    Button {
                        close()
                        a.run()
                    } label: {
                        VStack(spacing: 3) {
                            Image(systemName: a.systemImage).font(.body.weight(.semibold))
                            if roomy {
                                Text(a.label).font(.caption2.weight(.semibold)).lineLimit(1)
                            }
                        }
                        .foregroundStyle(a.tint)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        .background(a.tint.opacity(full && i == 0 ? 0.3 : 0.16),
                                    in: RoundedRectangle(cornerRadius: radius, style: .continuous))
                        .overlay(RoundedRectangle(cornerRadius: radius, style: .continuous)
                            .strokeBorder(a.tint.opacity(0.35), lineWidth: 1))
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(a.label)
                    .frame(width: full ? (i == 0 ? max(shown - Self.gap, 0) : 0) : (i == 0 ? first : Self.width))
                    .padding(edge == .leading ? .trailing : .leading, full && i != 0 ? 0 : Self.gap)
                    .opacity(full && i != 0 ? 0 : 1)
                }
            }
            .frame(width: max(shown, 0), alignment: edge == .leading ? .trailing : .leading)
            .clipped()
            .frame(height: size.height)
            .animation(.snappy(duration: 0.2), value: full)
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
            close()
            first.run()
            return
        }
        let flung = start + predicted
        let limit = reveal(side.count)
        let open = !side.isEmpty && abs(flung) > limit / 2 && (flung > 0) == (offset > 0)
        withAnimation(.snappy(duration: 0.25)) {
            offset = open ? limit * (offset > 0 ? 1 : -1) : 0
        }
        start = offset
        if !open, OpenCard.shared.id == id { OpenCard.shared.id = nil }
    }

    private func close() {
        armed = false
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
