import SwiftUI
import UIKit

// A reply being written, drawn at an even pace rather than as it arrives, and
// a message you send rising out of the composer: the desktop's
// `chat/smooth.ts` and `rise` in `chat/Items.tsx`.
//
// The stream comes in bursts: a few words, nothing for a tenth of a second, a
// sentence. Drawn as it came, the reply stuttered, and the list under it
// jumped a line at a time to keep up. So the text is let out a little every
// frame, at a speed that would use up what is waiting in about `lag` -- the
// speed set again whenever more comes, so a burst is spread over the gap
// after it instead of landing at once -- and the list glides to its end
// (`ListEnd.glide`).

/// How much of a growing text has been let out. A reference the view keeps
/// and moves on as it is drawn, frame by frame: nothing observes it, so
/// moving it does not draw anything again by itself.
@MainActor
final class Reveal {
    /// How far behind the stream the drawn text runs, at most and about.
    static let lag: Double = 0.25
    /// The slowest it is let out, in characters a second, so the last few
    /// words of a burst do not crawl.
    static let slowest: Double = 40

    private var text = ""
    private var count = 0
    private var shown: Double = 0
    private var speed: Double = slowest
    private var last: Date?

    /// Whether all of `text` is out, so the frames can stop.
    func caughtUp(_ text: String) -> Bool {
        UIAccessibility.isReduceMotionEnabled || (text == self.text && Int(shown) >= count)
    }

    /// As much of `text` as is out at `now`. A text that is not the last
    /// one's continuation is another text, and starts again.
    func shown(_ text: String, at now: Date) -> String {
        if UIAccessibility.isReduceMotionEnabled { return text }
        if text != self.text {
            if !text.hasPrefix(self.text) { shown = 0 }
            self.text = text
            count = text.count
            speed = max(Self.slowest, (Double(count) - shown) / Self.lag)
        }
        let step = last.map { max(0, min(now.timeIntervalSince($0), 0.1)) } ?? 0
        last = now
        shown = min(Double(count), shown + speed * step)
        if Int(shown) >= count { last = nil }
        return String(text.prefix(Int(shown)))
    }
}

/// Markdown being written, let out at an even pace.
struct SmoothMarkdown: View {
    let text: String
    @State private var reveal = Reveal()

    var body: some View {
        TimelineView(.animation(paused: reveal.caughtUp(text))) { context in
            MarkdownText(text: reveal.shown(text, at: context.date))
        }
    }
}

/// Where a part of a message being sent was on the screen, for it to rise
/// from: the text field's top leading corner, or the first file's in the
/// strip of them, and how wide that was.
struct Launch: Equatable {
    var origin: CGPoint
    var width: CGFloat?
}

/// Where each message on its way is in the list, on the screen, as the list
/// lays it out and glides: where its flight is headed (`FlightLayer`).
@MainActor @Observable
final class Flights {
    var targets: [UUID: CGRect] = [:]
}

/// Messages on their way, flying from the composer to their rows: over the
/// list, not in it. A row of the list is a collection view's cell, which is
/// set up again whenever the list changes, and that finished any animation
/// running in it -- the host's copy of the message arriving a tenth of a
/// second in landed it at once. The row itself is there all along, unseen,
/// saying where it is (`Flights`), and shown when the flight has landed.
struct FlightLayer: View {
    struct Flight: Identifiable {
        var id: UUID
        var prompt: Prompt
        var from: Launch
    }

    let flights: Flights
    let flying: [Flight]
    let landed: (UUID) -> Void
    @State private var origin: CGPoint = .zero

    var body: some View {
        ZStack(alignment: .topLeading) {
            ForEach(flying) { f in
                if let target = flights.targets[f.id] {
                    FlightBubble(prompt: f.prompt, from: f.from, target: target, origin: origin) { landed(f.id) }
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .allowsHitTesting(false)
        .onGeometryChange(for: CGPoint.self) { $0.frame(in: .global).origin } action: { origin = $0 }
    }
}

/// One message flying: drawn at its row's place and size, and moved there
/// from `from` -- and, given a width to grow from, from that size to its own
/// -- as Messages sends one. Where the row is moves as the list glides up to
/// make room; the flight is relative to it, so it ends in place however far
/// the list has moved meanwhile.
private struct FlightBubble: View {
    let prompt: Prompt
    let from: Launch
    let target: CGRect
    let origin: CGPoint
    let landed: () -> Void
    @State private var start: (offset: CGSize, scale: CGFloat)?
    @State private var there = false

    var body: some View {
        PromptContent(prompt: prompt, seq: nil)
            .frame(width: target.width, alignment: .trailing)
            .scaleEffect(there ? 1 : start?.scale ?? 1, anchor: .topLeading)
            .offset(there ? .zero : start?.offset ?? .zero)
            .offset(x: target.minX - origin.x, y: target.minY - origin.y)
            .opacity(start == nil && !there ? 0 : 1)
            .onAppear {
                if UIAccessibility.isReduceMotionEnabled {
                    there = true
                    return landed()
                }
                let scale = from.width.map { min(1, max(0.2, $0 / max(target.width, 1))) } ?? 1
                start = (CGSize(width: from.origin.x - target.minX, height: from.origin.y - target.minY), scale)
                // Drawn at the start first, then moved: the move is the next
                // update's.
                DispatchQueue.main.async {
                    withAnimation(.spring(duration: 0.46, bounce: 0.12)) { there = true } completion: { landed() }
                }
            }
    }
}
