import SwiftUI

/// The mark of the agent a session runs, as the desktop's `AgentMark`
/// (`apps/desktop/src/agents.tsx`) draws it: Claude Code's starburst, in its
/// own terracotta, OpenAI's knot for Codex, in the text's colour, and a plain
/// glyph for an agent the phone doesn't know yet.
///
/// The marks are Anthropic's and OpenAI's, used only to say which agent a
/// session runs, as T3 Code does; their outlines are the ones T3 Code draws,
/// in `Assets.xcassets/ClaudeMark` and `OpenAIMark`.
struct AgentMark: View {
    /// What the session's record calls it: `claude` unless it says otherwise.
    let agent: String?
    var size: CGFloat = 14

    private var kind: String { (agent ?? "claude").lowercased() }

    /// What the agent is called, as a turn's head says it.
    static func name(of agent: String?) -> String {
        let kind = (agent ?? "claude").lowercased()
        return kind == "claude" ? "Claude Code" : kind.prefix(1).uppercased() + kind.dropFirst()
    }

    /// Who makes it, for the agents the phone knows.
    static func maker(of agent: String?) -> String? {
        switch (agent ?? "claude").lowercased() {
        case "claude": "Anthropic"
        case "codex": "OpenAI"
        default: nil
        }
    }

    var body: some View {
        Group {
            if kind == "claude" {
                Image("ClaudeMark").resizable().scaledToFit()
            } else if kind == "codex" {
                Image("OpenAIMark").resizable().renderingMode(.template).scaledToFit()
            } else {
                Image(glyph: .agent).resizable().scaledToFit()
            }
        }
        .frame(width: size, height: size)
        .accessibilityLabel(Self.name(of: agent))
    }
}
