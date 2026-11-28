import SwiftUI

/// The mark of the agent a session runs, as the desktop's `AgentMark`
/// (`apps/desktop/src/agents.tsx`) draws it: Claude Code's starburst, in its
/// own terracotta, and a plain glyph for an agent the phone doesn't know yet.
///
/// The starburst is Anthropic's, used only to say which agent a session runs,
/// as T3 Code does; its outline is the one T3 Code draws, in
/// `Assets.xcassets/ClaudeMark`.
struct AgentMark: View {
    /// What the session's record calls it: `claude` unless it says otherwise.
    let agent: String?
    var size: CGFloat = 14

    private var kind: String { (agent ?? "claude").lowercased() }

    var body: some View {
        Group {
            if kind == "claude" {
                Image("ClaudeMark").resizable().scaledToFit()
            } else {
                Image(glyph: .agent).resizable().scaledToFit()
            }
        }
        .frame(width: size, height: size)
        .accessibilityLabel(kind == "claude" ? "Claude Code" : kind)
    }
}
