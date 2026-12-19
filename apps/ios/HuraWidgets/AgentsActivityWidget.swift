import ActivityKit
import AppIntents
import HuraKit
import SwiftUI
import WidgetKit

/// Every session on the Lock Screen, in the Dynamic Island, on CarPlay's
/// dashboard and in the Watch's Smart Stack as one activity: how many agents
/// are working and how many need you, over a row for each, the ones waiting
/// on you first, each row as the desktop's sidebar and the app's list draw a
/// session: its state as a dot in its colour, its title, and the state's word.
/// Allow and Deny, for the row waiting on a permission, where there is room
/// to answer: not on CarPlay, which shows the session that matters and its
/// state, and is answered from the phone.
///
/// Each row's text comes sealed, as a notification's does, and is opened here
/// with its own server's key.
struct AgentsActivityWidget: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: AgentsActivityAttributes.self) { context in
            let shown = AgentsShown(context.state, stale: context.isStale)
            AgentsContent(shown: shown)
                .activityBackgroundTint(AgentsShown.background)
                .activitySystemActionForegroundColor(.primary)
                .widgetURL(shown.link)
        } dynamicIsland: { context in
            let shown = AgentsShown(context.state, stale: context.isStale)
            return DynamicIsland {
                DynamicIslandExpandedRegion(.leading) {
                    HStack(spacing: 5) {
                        Mark(size: 15)
                        Text(shown.state.allDone || shown.stale ? shown.short : "\(shown.state.active)")
                            .font(.system(size: 13, weight: .bold))
                            .foregroundStyle(shown.heroTint)
                    }
                    .padding(.leading, 4)
                    .padding(.vertical, 4)
                }
                DynamicIslandExpandedRegion(.bottom) {
                    VStack(alignment: .leading, spacing: 5) {
                        ForEach(shown.rows.prefix(3)) { AgentLine(row: $0) }
                        AgentAnswers(row: shown.asking)
                    }
                    .padding(.horizontal, 8)
                    .padding(.vertical, 2)
                }
            } compactLeading: {
                Mark(size: 14)
            } compactTrailing: {
                // While agents only work, the dot and no count: words only
                // for something to look at.
                if let word = shown.compactWord {
                    Text(word)
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(shown.heroTint)
                        .lineLimit(1)
                        .minimumScaleFactor(0.5)
                } else {
                    StateDot(phase: shown.hero?.phase ?? .working, stale: shown.stale, size: 8)
                        .padding(.trailing, 4)
                        .accessibilityLabel(shown.headline)
                }
            } minimal: {
                if let hero = shown.hero {
                    StateDot(phase: hero.phase, stale: hero.stale, size: 8)
                } else {
                    Mark(size: 11)
                }
            }
            .widgetURL(shown.link)
            .keylineTint(shown.heroTint)
        }
        // On CarPlay's dashboard and the Watch's Smart Stack too, as the
        // `.small` family (`AgentsContent`).
        .supplementalActivityFamilies([.small, .medium])
    }
}

/// The Lock Screen's banner, or on CarPlay and the Watch the small one.
struct AgentsContent: View {
    let shown: AgentsShown
    @Environment(\.activityFamily) private var family

    var body: some View {
        switch family {
        case .small: AgentsSmall(shown: shown)
        default: AgentsBanner(shown: shown)
        }
    }
}

/// CarPlay's dashboard and the Watch's Smart Stack: the counts, and the
/// session that matters (the first waiting on you, or failed, or working),
/// big enough to read at a glance from a car's seat. No buttons: a
/// permission is answered on the phone.
struct AgentsSmall: View {
    let shown: AgentsShown

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 6) {
                Mark(size: 13)
                Text(heading)
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                Spacer(minLength: 0)
            }
            if let hero = shown.hero {
                HStack(alignment: .top, spacing: 7) {
                    StateDot(phase: hero.phase, stale: hero.stale, size: 8)
                        .padding(.top, 1)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(hero.title)
                            .font(.system(size: 14, weight: .semibold))
                            .lineLimit(2)
                            .fixedSize(horizontal: false, vertical: true)
                        Text(hero.status)
                            .font(.system(size: 12, weight: .semibold))
                            .foregroundStyle(PhaseTint.of(hero.phase, stale: hero.stale))
                            .lineLimit(1)
                    }
                }
            }
        }
        .padding(.horizontal, 11)
        .padding(.vertical, 9)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }

    /// What the session under it doesn't say: how many others work, or how
    /// it all ended, so the card's two lines never repeat each other.
    private var heading: String {
        let state = shown.state
        if shown.stale && !state.allDone { return "Out of date" }
        if state.allDone {
            // The session under it says it failed; the heading, what else.
            if state.failed > 0 { return state.rows.count > 1 ? "+\(state.rows.count - 1) more" : "hura" }
            return "All done"
        }
        let waitingHero = shown.hero.map { $0.phase.isWaiting } ?? false
        let others = waitingHero ? state.working : state.active - 1
        if others <= 0 { return state.waiting > 1 ? "\(state.waiting) need you" : "hura" }
        return waitingHero ? "\(others) working" : "+\(others) more"
    }
}

/// What the activity shows, worked out once per drawing: each row with its
/// text opened, and an activity past its stale date saying so on every row
/// that hasn't finished, so it can't claim agents still work.
struct AgentsShown {
    struct Row: Identifiable {
        var id: String
        var serverID: String
        var session: String
        var phase: SessionPhase
        /// "Out of date" in place of the phase's, when stale.
        var status: String
        var stale: Bool
        var askID: String?
        var title: String
        var project: String
        /// Whether its text was read: Allow is only an answer if the screen
        /// says what it allows.
        var readable: Bool
    }

    /// Clear, on iOS 26, lets the system's glass show through, as T3 Code's
    /// does; before it, the system's own surface.
    static var background: Color? {
        if #available(iOS 26, *) { return .clear }
        return nil
    }

    var state: AgentsActivityState
    var stale: Bool
    var rows: [Row]

    init(_ state: AgentsActivityState, stale: Bool, keys: PushKeyStore = Shown.keys) {
        self.state = state
        self.stale = stale
        rows = state.rows.map { r in
            let text = r.text(keys: keys)
            let server = (try? keys.name(serverID: r.serverID)) ?? nil
            let outOfDate = stale && !r.phase.isOver
            return Row(id: r.id, serverID: r.serverID, session: r.session, phase: r.phase,
                       status: outOfDate ? "Out of date" : r.phase.status, stale: outOfDate, askID: r.state.askID,
                       title: text?.title ?? r.session, project: text?.subtitle ?? server ?? "",
                       readable: text != nil)
        }
    }

    var hero: Row? {
        guard let h = state.hero else { return nil }
        return rows.first { $0.id == h.id }
    }

    /// The row waiting on a permission, which Allow and Deny answer.
    var asking: Row? { stale ? nil : rows.first { $0.phase == .permission && $0.askID != nil } }

    var heroTint: Color { hero.map { PhaseTint.of($0.phase, stale: $0.stale) } ?? PhaseTint.of(.working, stale: stale) }

    var headline: String { stale && !state.allDone ? "Agent status out of date" : state.headline }
    var short: String { stale && !state.allDone ? "Out of date" : state.short }
    var compactWord: String? { stale ? "Out of date" : state.compactWord }

    /// What a tap opens: the first waiting on you, or the first.
    var link: URL? {
        guard let row = rows.first(where: { $0.phase.isWaiting }) ?? rows.first else { return nil }
        return SessionActivity.url(serverID: row.serverID, session: row.session)
    }
}

/// The Lock Screen's banner: the mark and the counts over the rows.
struct AgentsBanner: View {
    let shown: AgentsShown

    var body: some View {
        VStack(alignment: .leading, spacing: 7) {
            ZStack {
                HStack(spacing: 0) {
                    Mark(size: 13)
                    Spacer(minLength: 0)
                }
                HStack(spacing: 6) {
                    Text(shown.headline)
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(shown.state.allDone ? shown.heroTint : .primary)
                        .lineLimit(1)
                    if let attention = shown.state.attention, !shown.stale {
                        Text("·").font(.system(size: 13)).foregroundStyle(.secondary)
                        Text(attention)
                            .font(.system(size: 13, weight: .semibold))
                            .foregroundStyle(PhaseTint.of(.permission, stale: false))
                            .lineLimit(1)
                    }
                }
            }
            ForEach(shown.rows.prefix(5)) { AgentLine(row: $0) }
            AgentAnswers(row: shown.asking)
                .padding(.top, 4)
        }
        .padding(14)
    }
}

/// A session as one line, as the sidebar's row: its state as a dot, its
/// title, its project, and the state's word in its colour.
struct AgentLine: View {
    let row: AgentsShown.Row

    var body: some View {
        HStack(alignment: .center, spacing: 8) {
            StateDot(phase: row.phase, stale: row.stale, size: 8)
            Text(row.title)
                .font(.system(size: 13, weight: .semibold))
                .foregroundStyle(.primary)
                .lineLimit(1)
            // Plain texts share what room there is, so both shorten together.
            Text(row.project)
                .font(.system(size: 11))
                .foregroundStyle(.secondary)
                .lineLimit(1)
            Spacer(minLength: 8)
            Text(row.status)
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(PhaseTint.of(row.phase, stale: row.stale))
                .layoutPriority(1)
        }
    }
}

/// Allow and Deny for the row waiting on a permission.
struct AgentAnswers: View {
    let row: AgentsShown.Row?

    var body: some View {
        if let row, let ask = row.askID {
            // Allow as the app's primary, cream on the dark (deep green on
            // the light) with its ink; Deny quieter, coral on a tint of it.
            HStack(spacing: 10) {
                Button(intent: DenyIntent(serverID: row.serverID, session: row.session, askID: ask)) {
                    Label("Deny", systemImage: "xmark")
                        .font(.footnote.weight(.semibold))
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(.bordered)
                .tint(PhaseTint.of(.failed, stale: false))
                if row.readable {
                    Button(intent: AllowIntent(serverID: row.serverID, session: row.session, askID: ask)) {
                        Label("Allow", systemImage: "checkmark")
                            .font(.footnote.weight(.semibold))
                            .foregroundStyle(Grove.accentInk)
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(Grove.accent)
                }
            }
            .buttonBorderShape(.capsule)
        }
    }
}

/// hura's mark, small, where T3 Code puts its own.
struct Mark: View {
    let size: CGFloat

    var body: some View {
        Image("Logo")
            .resizable()
            .frame(width: size, height: size)
            .clipShape(RoundedRectangle(cornerRadius: size * 0.225, style: .continuous))
            .accessibilityLabel("hura")
    }
}

/// A session's state as the app's list and the desktop's sidebar mark it: a
/// dot in its colour, ringed while it works or waits on you; plain when it
/// failed or finished; hollow when it ended or is out of date.
struct StateDot: View {
    let phase: SessionPhase
    let stale: Bool
    let size: CGFloat

    var body: some View {
        let tint = PhaseTint.of(phase, stale: stale)
        Group {
            if stale || phase == .ended {
                Circle().strokeBorder(tint, lineWidth: 1.5)
            } else {
                Circle()
                    .fill(tint)
                    .background {
                        if !phase.isOver {
                            Circle().fill(tint.opacity(0.25)).padding(-size * 0.4)
                        }
                    }
            }
        }
        .frame(width: size, height: size)
        .padding(size * 0.4)
        .accessibilityLabel(phase.status)
    }
}

/// The app's accent and what is drawn on it, for Allow: cream with
/// green-black in dark, deep green with cream in light (`Theme.swift`).
enum Grove {
    static let accent = Color(UIColor { $0.userInterfaceStyle == .light ? UIColor(red: 0.114, green: 0.294, blue: 0.212, alpha: 1) : UIColor(red: 0.914, green: 0.839, blue: 0.690, alpha: 1) })
    static let accentInk = Color(UIColor { $0.userInterfaceStyle == .light ? UIColor(red: 0.965, green: 0.925, blue: 0.847, alpha: 1) : UIColor(red: 0.043, green: 0.090, blue: 0.067, alpha: 1) })
}

/// The app's states in Grove's colours (`Theme.swift`): the deeper ones where
/// the activity is drawn light, the brighter ones on the dark material iPhone
/// uses; waiting on you, for a permission or an answer, in amber; plain
/// secondary when out of date; and the system's own colour where the activity
/// is drawn in one (StandBy at night, an accented Lock Screen).
enum PhaseTint {
    static func of(_ phase: SessionPhase, stale: Bool) -> Color {
        if stale { return .secondary }
        return Color(UIColor { traits in
            let light = traits.userInterfaceStyle == .light
            let hex: UInt32 = switch phase {
            case .permission: light ? 0xA86200 : 0xF0B45A
            case .input: light ? 0xA86200 : 0xF0B45A
            case .failed: light ? 0xC03A2B : 0xFF7B6B
            case .done: light ? 0x1D7A4B : 0x7BD69F
            case .ended: light ? 0x636D63 : 0xA09E8F
            case .working: light ? 0x1F6FB0 : 0x8AD8FF
            }
            return UIColor(red: CGFloat((hex >> 16) & 0xFF) / 255, green: CGFloat((hex >> 8) & 0xFF) / 255,
                           blue: CGFloat(hex & 0xFF) / 255, alpha: 1)
        })
    }
}

#Preview("Agents", as: .content, using: AgentsActivityAttributes()) {
    AgentsActivityWidget()
} contentStates: {
    AgentsActivityState(rows: [
        AgentRow(serverID: "h_a", session: "fix-tests",
                 state: SessionActivityState(phase: .permission, at: .now, askID: "toolu_1",
                                             title: "Fix the flaky login test", subtitle: "scope-creep", body: "Bash: npm test")),
        AgentRow(serverID: "h_a", session: "cache",
                 state: SessionActivityState(phase: .working, at: .now.addingTimeInterval(-60),
                                             title: "Pick a cache backend", subtitle: "scope-creep", body: "Claude is working")),
        AgentRow(serverID: "h_b", session: "docs",
                 state: SessionActivityState(phase: .done, at: .now.addingTimeInterval(-600),
                                             title: "Tidy the README", subtitle: "hura", body: "Done")),
    ])
}
