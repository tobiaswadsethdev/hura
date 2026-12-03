import Foundation
import HuraKit

/// Where the server's triage (`HuraKit.Triage`) puts a worktree on this
/// phone's list, as the desktop places it (`apps/desktop/src/triage.ts`).
///
/// Kept on the server, so pinning something here pins it on the desktop too.
/// What it means for the list is drawn here, against this phone's clock and
/// what it knows of each agent: a worktree that is waiting on you is never
/// kept out of sight by any of it, so a settled or snoozed one that asks
/// something comes back to its project.
extension Triage {
    /// Where a worktree is drawn.
    enum Place: Equatable {
        case pinned, active, snoozed, settled
    }

    /// Where it goes at `now`. One that needs you stays in sight, pinned if
    /// it was.
    func place(needsYou: Bool, now: Date) -> Place {
        if let until = snoozedUntil, until > now, !needsYou { return .snoozed }
        if settled != nil, !needsYou { return .settled }
        return pinned ? .pinned : .active
    }

    /// The times a worktree can be snoozed until, from `now`: an hour, this
    /// evening (six o'clock, while it is still before five), tomorrow morning
    /// and next Monday morning (nine).
    static func snoozeChoices(now: Date = Date(), calendar: Calendar = .current) -> [(label: String, until: Date)] {
        func at(days: Int, hour: Int) -> Date {
            let day = calendar.date(byAdding: .day, value: days, to: calendar.startOfDay(for: now)) ?? now
            return calendar.date(bySettingHour: hour, minute: 0, second: 0, of: day) ?? day
        }
        // Sunday is 1 to a calendar; the days to the coming Monday, a whole
        // week on a Monday.
        let weekday = calendar.component(.weekday, from: now) - 1
        let monday = (8 - weekday) % 7 == 0 ? 7 : (8 - weekday) % 7
        var choices: [(label: String, until: Date)] = [("For an Hour", now.addingTimeInterval(3600))]
        if calendar.component(.hour, from: now) < 17 {
            choices.append(("Until This Evening", at(days: 0, hour: 18)))
        }
        choices.append(("Until Tomorrow Morning", at(days: 1, hour: 9)))
        choices.append(("Until Next Week", at(days: monday, hour: 9)))
        return choices
    }

    /// The soonest a snoozed worktree comes back after `now`, when the list
    /// has to be placed again.
    static func nextWake(of sessions: [Session], after now: Date) -> Date? {
        sessions.compactMap(\.triage.snoozedUntil).filter { $0 > now }.min()
    }
}
