import HuraKit
import SwiftUI
import UIKit

/// The desktop's palette, Grove, as the custom properties at the top of
/// `apps/desktop/src/style.css` name it: hura's own, from the icon. A
/// green-black canvas with cream ink and cards one step up in green in dark,
/// cream paper with deep green ink in light, cream (or deep green) for the
/// primary action, and the pod's blue glow for an agent at work. Named for
/// what they mean, so a screen asks for `.surface` rather than a shade, and
/// the phone and the desktop are one thing. See docs/plans/grove.md.
///
/// Borders and fills are the foreground at an alpha (`.line`, `.hover`), as on
/// the desktop, so a card can sit on any of these and its edge reads the same.
///
/// Nothing may use a state's colour for anything but that state: the blue
/// that means "an agent is working" cannot also decorate a heading.
extension Color {
    // Surfaces

    /// The canvas: a conversation, a list.
    static let canvas = Color(dark: 0x0B1711, light: 0xFBF7EE)
    /// Raised: a card, a sheet, the composer.
    static let surface = Color(dark: 0x13261C, light: 0xFFFDF8)
    /// A step further: your own message, a chip, a track.
    static let surface2 = Color(dark: 0x1A3125, light: 0xEFE6D2)
    /// Where code is shown: barely off the canvas.
    static let sunken = Color(dark: 0x08110C, light: 0xF5EFE2)

    // Text

    static let ink = Color(dark: 0xF3EAD7, light: 0x14261C)
    static let dim = Color(dark: 0xA09E8F, light: 0x636D63)
    /// Third rank: a hint under a label, a count beside a name.
    static let dimmer = Color(dark: 0x686B60, light: 0x959B92)

    // Lines and fills, the foreground at an alpha

    static let line = Color(UIColor { $0.isDark ? UIColor(hex: 0xF3EAD7, alpha: 0.085) : UIColor(hex: 0x14261C, alpha: 0.1) })
    static let lineStrong = Color(UIColor { $0.isDark ? UIColor(hex: 0xF3EAD7, alpha: 0.13) : UIColor(hex: 0x14261C, alpha: 0.17) })
    static let hover = Color(UIColor { $0.isDark ? UIColor(hex: 0xF3EAD7, alpha: 0.05) : UIColor(hex: 0x14261C, alpha: 0.045) })
    static let selected = Color(UIColor { $0.isDark ? UIColor(hex: 0xF3EAD7, alpha: 0.09) : UIColor(hex: 0x14261C, alpha: 0.075) })

    // The states: the pod's glow for working, amber for waiting on you, green
    // for done, coral-red for failed.

    /// The desktop's `--working`.
    static let working = Color(dark: 0x8AD8FF, light: 0x1F6FB0)
    /// Waiting on you: `--attention`.
    static let attention = Color(dark: 0xF0B45A, light: 0xA86200)
    static let ok = Color(dark: 0x7BD69F, light: 0x1D7A4B)
    static let bad = Color(dark: 0xFF7B6B, light: 0xC03A2B)
    static let warn = Color(dark: 0xF39A4A, light: 0xB25300)
    /// A card laid on the canvas: the ink at a low alpha in dark, paper a
    /// little see-through in light, so the canvas's glow shows through it as
    /// it does through the glass over it. `.surface` stays opaque, for what
    /// floats over other content (a sheet, a menu, the composer).
    static let cardTint = Color(UIColor { $0.isDark ? UIColor(hex: 0xF3EAD7, alpha: 0.06) : UIColor(hex: 0xFFFFFF, alpha: 0.72) })
    /// The glow the canvas is lit by from the top: the pod's green in dark,
    /// a warmer cream in light.
    static let canvasGlow = Color(dark: 0x1B4A34, light: 0xF1E6CC)

    /// The stop button's fill, a little deeper than `.bad`.
    static let stop = Color(dark: 0xEF5548, light: 0xD23A2A)

    // The accent is the asset catalogue's `AccentColor`: cream in dark, deep
    // green in light, never blue, which is working's.

    /// What is drawn on the accent: a glyph on the send button, a tick.
    /// Green-black on the cream, cream on the deep green.
    static let accentInk = Color(dark: 0x0B1711, light: 0xF6ECD8)
    /// The accent where the system draws white on it -- a swipe action's
    /// button -- and the cream would leave the white unreadable: the icon's
    /// deep green, a step lighter in dark.
    static let accentFill = Color(dark: 0x2F6D53, light: 0x1D4B36)

    /// A colour in each appearance, as `0xRRGGBB`.
    init(dark: UInt32, light: UInt32) {
        self.init(UIColor { $0.isDark ? UIColor(hex: dark) : UIColor(hex: light) })
    }
}

extension ShapeStyle where Self == Color {
    static var canvas: Color { .canvas }
    static var surface: Color { .surface }
    static var surface2: Color { .surface2 }
    static var ink: Color { .ink }
    static var dim: Color { .dim }
    static var dimmer: Color { .dimmer }
    static var line: Color { .line }
    static var working: Color { .working }
    static var attention: Color { .attention }
    static var ok: Color { .ok }
    static var bad: Color { .bad }
}

/// The desktop's radii: a row 6, a control 8, a card 12, the composer and a
/// sheet 16.
enum Radius {
    static let row: CGFloat = 6
    static let control: CGFloat = 8
    static let card: CGFloat = 12
    static let composer: CGFloat = 16
}

enum Titles {
    /// Large titles in New York, Grove's serif, as the desktop's page titles
    /// are; the inline title stays in the system's sans. Through the bar's
    /// appearance, since SwiftUI has no say over the navigation title's
    /// face. Called once at launch.
    @MainActor static func useSerif() {
        let base = UIFont.preferredFont(forTextStyle: .largeTitle).fontDescriptor
        guard let serif = base.withDesign(.serif)?.withSymbolicTraits(.traitBold) else { return }
        UINavigationBar.appearance().largeTitleTextAttributes = [.font: UIFont(descriptor: serif, size: 0)]
    }
}

extension View {
    /// A card in T3 Code's shape: the surface, 12 round, with a hairline.
    func card(radius: CGFloat = Radius.card, fill: Color = .cardTint) -> some View {
        background(fill, in: RoundedRectangle(cornerRadius: radius, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: radius, style: .continuous).strokeBorder(Color.line, lineWidth: 1))
    }
}

/// A form as the overhauled screens have one -- a project's defaults, the
/// usage page: grouped rows on the surface over the canvas, rather than the
/// system's greys, so a form and the list it opened from are one thing. Its
/// switches and pickers are the accent, as T3 Code's are, not the system's
/// green.
///
/// A row can still ask for another background of its own, as a button laid
/// straight on the canvas does.
struct CanvasForm<Content: View>: View {
    @ViewBuilder var content: Content

    var body: some View {
        Form {
            Group { content }
                .listRowBackground(Color.cardTint)
        }
        .canvasBackground()
    }
}

extension View {
    /// The canvas behind a list or a form, in place of the system's grouped
    /// background, with its controls in the accent.
    func canvasBackground() -> some View {
        scrollContentBackground(.hidden)
            .groveCanvas()
            .tint(.accentColor)
    }

    /// Grove's canvas behind a screen, to its edges: see `GroveCanvas`.
    func groveCanvas() -> some View {
        background(GroveCanvas().ignoresSafeArea())
    }
}

/// The canvas a screen is drawn on: `.canvas`, lit from above the top edge by
/// `.canvasGlow`, as the icon's pod is lit from its heart. The glass bars and
/// the tinted cards over it take its colour, which is most of what makes the
/// phone Grove's rather than the system's grey. Gone by a screen's middle, so
/// whatever fades into `.canvas` lower down (the composer's edge) meets it.
struct GroveCanvas: View {
    var body: some View {
        Color.canvas.overlay {
            GeometryReader { g in
                RadialGradient(
                    colors: [Color.canvasGlow, Color.canvasGlow.opacity(0)],
                    center: UnitPoint(x: 0.5, y: -0.08),
                    startRadius: 0,
                    endRadius: max(g.size.width * 1.1, 420)
                )
            }
        }
    }
}

/// A word in a capsule beside a name: a ticket's status, a pull request's
/// draft. Grey on the second surface unless it is a state, whose colour says
/// so (`StatusBadge` for a session's).
struct WordChip: View {
    let text: String
    var color: Color?

    init(_ text: String, color: Color? = nil) {
        self.text = text
        self.color = color
    }

    var body: some View {
        Text(text)
            .font(.caption.weight(.medium))
            .lineLimit(1)
            .padding(.horizontal, 7)
            .padding(.vertical, 2)
            .foregroundStyle(color ?? .dim)
            .background(color.map { $0.opacity(0.16) } ?? Color.surface2, in: Capsule())
            .fixedSize()
    }
}

/// A place's or a thing's mark on a tile, as a server's row has it: the glyph
/// grey on the second surface, so a list of servers, trackers or devices
/// reads the same.
struct GlyphTile: View {
    let glyph: Glyph
    var size: CGFloat = 38

    var body: some View {
        Image(glyph: glyph)
            .font(size >= 34 ? .title3 : .body)
            .foregroundStyle(.dim)
            .frame(width: size, height: size)
            .background(Color.surface2, in: RoundedRectangle(cornerRadius: Radius.control, style: .continuous))
            .accessibilityHidden(true)
    }
}

/// How long ago a tracker's time was, as a session's card says its age:
/// `4h`. Empty when the time can't be read.
func ago(_ iso: String?) -> String {
    guard let iso, let d = ISO8601DateFormatter.lenient(iso) else { return "" }
    return age(Int64(d.timeIntervalSince1970))
}

extension UITraitCollection {
    var isDark: Bool { userInterfaceStyle == .dark }
}

extension UIColor {
    convenience init(hex: UInt32, alpha: CGFloat = 1) {
        self.init(red: CGFloat((hex >> 16) & 0xFF) / 255, green: CGFloat((hex >> 8) & 0xFF) / 255,
                  blue: CGFloat(hex & 0xFF) / 255, alpha: alpha)
    }
}

/// What a ticket or a pull request is, at the top of its screen and on the
/// canvas rather than in a row: where it is from, its title, and its chips.
/// A section of a `CanvasForm` of its own, with no surface behind it.
///
/// A ticket and a pull request are read in one shape, as on the desktop: a
/// mark with the key and what it is, the title, where it stands as a pill
/// with what matters beside it, then the facts as rows, then what there is to
/// read.
struct DetailHeader<Chips: View>: View {
    let glyph: Glyph
    let overline: String
    let title: String
    @ViewBuilder var chips: Chips

    var body: some View {
        // The section's header rather than a row of it: a row's cell clips
        // to its rounded corners, which cut into the glyph and the first chip.
        Section {} header: {
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 6) {
                    Image(glyph: glyph)
                    Text(overline).lineLimit(1)
                }
                .font(.footnote.weight(.medium))
                .foregroundStyle(.dim)
                Text(title)
                    .font(.title3.weight(.semibold))
                    .fontDesign(.serif)
                    .foregroundStyle(.ink)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                HStack(spacing: 6) { chips }
                    .font(.footnote)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .textCase(nil)
            .listRowInsets(EdgeInsets(top: 4, leading: 4, bottom: 4, trailing: 4))
        }
    }
}

/// A search field drawn as the system's, for a list that wants it among its
/// rows rather than in the navigation bar.
struct SearchField: View {
    let prompt: String
    @Binding var text: String
    @FocusState private var focused: Bool

    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: "magnifyingglass").foregroundStyle(.dim)
            TextField(prompt, text: $text)
                .focused($focused)
                .submitLabel(.search)
                .autocorrectionDisabled()
                .textInputAutocapitalization(.never)
                .foregroundStyle(.ink)
            if !text.isEmpty {
                Button {
                    text = ""
                } label: {
                    Image(systemName: "xmark.circle.fill").foregroundStyle(.dimmer)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Clear")
            }
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 8)
        .background(Color.surface2, in: Capsule())
        .contentShape(Capsule())
        .onTapGesture { focused = true }
    }
}

/// Someone in a detail's facts: their tile and name, or what having nobody
/// there means.
struct PersonValue: View {
    let person: IssuePerson?
    var nobody = "Unassigned"

    var body: some View {
        HStack(spacing: 6) {
            if let person {
                PersonTile(name: person.name, avatar: person.avatar, size: 18)
                Text(person.me ? "\(person.name) (you)" : person.name).lineLimit(1)
            } else {
                Text(nobody)
            }
        }
    }
}

/// Who wrote something, as a project is marked: the same tile for the same
/// name, with the name and when beside it.
struct Byline: View {
    let name: String
    /// Their picture, where the tracker has one (see `PersonTile`).
    var avatar: String?
    var me = false
    var when: String?
    var note: String?

    var body: some View {
        HStack(spacing: 8) {
            PersonTile(name: name, avatar: avatar, size: 22)
            Text(me ? "\(name) (you)" : name)
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(.ink)
                .lineLimit(1)
            if let when, !when.isEmpty {
                Text(when).font(.footnote).foregroundStyle(.dimmer).lineLimit(1)
            }
            if let note {
                Text(note).font(.footnote).foregroundStyle(.dimmer).lineLimit(1)
            }
        }
    }
}

/// A comment being written, in the chat composer's shape: the words, and a
/// round send button in the accent once there is something to send.
struct CommentBox: View {
    let prompt: String
    @Binding var text: String
    let busy: Bool
    /// Where focus is put from outside: a quote, say, brings the words here.
    var focus: FocusState<Bool>.Binding?
    let send: () -> Void
    @FocusState private var own: Bool

    private var ready: Bool { !busy && !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    var body: some View {
        HStack(alignment: .bottom, spacing: 8) {
            TextField(prompt, text: $text, axis: .vertical)
                .lineLimit(1...8)
                .focused(focus ?? $own)
                .foregroundStyle(.ink)
                .padding(.vertical, 5)
            Button(action: send) {
                ZStack {
                    Circle().fill(ready ? Color.accentColor : Color.surface2)
                    if busy {
                        Spinner().foregroundStyle(Color.dim)
                    } else {
                        Image(systemName: "arrow.up")
                            .font(.system(size: 14, weight: .bold))
                            .foregroundStyle(ready ? Color.accentInk : Color.dimmer)
                    }
                }
                .frame(width: 30, height: 30)
            }
            .buttonStyle(.borderless)
            .disabled(!ready)
            .accessibilityLabel("Comment")
        }
    }
}
