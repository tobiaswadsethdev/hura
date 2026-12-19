import HuraKit
import SwiftUI

/// What a conversation waits on you for, as something to answer. Claude Code
/// asks three kinds of thing through one callback: a tool it wants to run
/// (allowed, allowed from now on, or declined with what to do instead), a
/// question with choices, and a plan to approve into a mode or send back.
/// The desktop draws the first and last as cards in the conversation
/// (`chat/Ask.tsx`) and a question in a drawer on the composer
/// (`chat/Questions.tsx`); here all three stand on the glass over the
/// composer, in the app's own surfaces, with the waiting colour kept for the
/// mark that says what is asked.
struct AskCard: View {
    let ask: Ask
    let enabled: Bool
    /// The most the card may stand: a question scrolls within it, its head
    /// and its buttons kept in sight.
    var height: CGFloat = .infinity
    let onAnswer: (ChatDecision) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            switch ask.tool {
            case "AskUserQuestion": QuestionsForm(ask: ask, height: height - 28, onAnswer: onAnswer)
            case "ExitPlanMode": PlanForm(ask: ask, onAnswer: onAnswer)
            default: PermissionForm(ask: ask, onAnswer: onAnswer)
            }
        }
        .disabled(!enabled)
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

private struct PermissionForm: View {
    let ask: Ask
    let onAnswer: (ChatDecision) -> Void
    @State private var declining = false
    @State private var message = ""
    @FocusState private var typing: Bool

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            Image(glyph: .waiting).foregroundStyle(Color.attention)
            VStack(alignment: .leading, spacing: 4) {
                Text(ask.summary).font(.subheadline.weight(.semibold))
                if let d = ask.description, !d.isEmpty, !ask.summary.contains(d) {
                    Text(d).font(.caption).foregroundStyle(.secondary)
                }
                if let r = ask.reason { Text(r).font(.caption).foregroundStyle(.secondary) }
                if let p = ask.blockedPath { Text("Outside the working copy: \(p)").font(.caption).foregroundStyle(.secondary) }
                if ask.agent != nil { Text("Asked by a subagent").font(.caption).foregroundStyle(.secondary) }
            }
        }
        preview
        if declining {
            HStack {
                TextField("What to do instead (optional)", text: $message)
                    .textFieldStyle(.roundedBorder)
                    .focused($typing)
                    .onAppear { typing = true }
                    .submitLabel(.send)
                    .onSubmit(decline)
                Button("Decline", role: .destructive, action: decline)
                    .buttonStyle(.borderedProminent)
                    .tint(Color.bad)
            }
            Button("Back") { declining = false }.font(.caption)
        } else {
            HStack {
                Button {
                    onAnswer(ChatDecision(allow: true))
                } label: {
                    Label("Allow", systemImage: "checkmark").frame(maxWidth: .infinity)
                }
                .prominentButton()
                Button(role: .destructive) {
                    declining = true
                } label: {
                    Label("Decline…", systemImage: "xmark")
                        .foregroundStyle(Color.bad)
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(.bordered)
                .tint(Color.bad)
            }
            if ask.canRemember {
                Button("Allow, and don't ask again") {
                    onAnswer(ChatDecision(allow: true, always: true))
                }
                .font(.footnote)
            }
        }
    }

    @ViewBuilder
    private var preview: some View {
        let text = { (key: String) in ask.input[key]?.string ?? "" }
        switch ask.tool {
        case "Bash":
            code(text("command"))
        case "Edit":
            VStack(alignment: .leading, spacing: 0) {
                ForEach(Array(text("old_string").split(separator: "\n", omittingEmptySubsequences: false).prefix(20).enumerated()), id: \.offset) {
                    // The states' red and green, as the desktop's diff has
                    // them: the system's are too pale on the light canvas.
                    Text("- " + $0.element).foregroundStyle(Color.bad)
                }
                ForEach(Array(text("new_string").split(separator: "\n", omittingEmptySubsequences: false).prefix(20).enumerated()), id: \.offset) {
                    Text("+ " + $0.element).foregroundStyle(Color.ok)
                }
            }
            .font(.caption.monospaced())
            .padding(8)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Color.well, in: RoundedRectangle(cornerRadius: 6))
        case "Write":
            code(text("content").split(separator: "\n", omittingEmptySubsequences: false).prefix(20).joined(separator: "\n"))
        default:
            EmptyView()
        }
    }

    private func code(_ s: String) -> some View {
        ScrollView(.horizontal) {
            Text(s).font(.caption.monospaced()).textSelection(.enabled).padding(8)
        }
        .frame(maxHeight: 160)
        .background(Color.well, in: RoundedRectangle(cornerRadius: 6))
    }

    private func decline() {
        let m = message.trimmingCharacters(in: .whitespacesAndNewlines)
        onAnswer(ChatDecision(allow: false, message: m.isEmpty ? nil : m))
    }
}

/// A question, as the desktop's drawer asks it (`chat/Questions.tsx`) and T3
/// Code's: one at a time with where you are ("1/2"), its choices as rows to
/// tap, and a line of your own under them. A choice of one goes on to the
/// next question by itself; the last is sent with the button.
private struct QuestionsForm: View {
    let ask: Ask
    let height: CGFloat
    let onAnswer: (ChatDecision) -> Void
    @State private var step = 0
    @State private var chosen: [Int: [String]] = [:]
    @State private var typed: [Int: String] = [:]
    @FocusState private var typing: Bool

    fileprivate struct Option {
        var label: String
        var description: String?
        var preview: String?
    }

    fileprivate struct Question {
        var question: String
        var header: String?
        var options: [Option]
        var multiSelect: Bool
    }

    private var questions: [Question] {
        guard case let .array(list)? = ask.input["questions"] else { return [] }
        return list.map { q in
            var options: [Option] = []
            if case let .array(os)? = q["options"] {
                options = os.map {
                    Option(label: $0["label"]?.string ?? "",
                           description: $0["description"]?.string.flatMap { $0.isEmpty ? nil : $0 },
                           preview: $0["preview"]?.string.flatMap { $0.isEmpty ? nil : $0 })
                }
            }
            return Question(question: q["question"]?.string ?? "",
                            header: q["header"]?.string.flatMap { $0.isEmpty ? nil : $0 },
                            options: options, multiSelect: q["multiSelect"]?.bool ?? false)
        }
    }

    /// Your own words if there are any, else the choices picked.
    private func answer(_ i: Int) -> String {
        let own = (typed[i] ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        return own.isEmpty ? (chosen[i] ?? []).joined(separator: ", ") : own
    }

    var body: some View {
        let qs = questions
        let at = min(step, max(qs.count - 1, 0))
        VStack(alignment: .leading, spacing: 12) {
            head(qs, at)
            if at < qs.count {
                // The question and its choices scroll where they are more
                // than there is room for, between a head and buttons that
                // stay: the button that sends was otherwise under the fold.
                ViewThatFits(in: .vertical) {
                    page(qs[at], at)
                    ScrollView { page(qs[at], at) }
                        .scrollBounceBehavior(.basedOnSize)
                }
                .frame(maxHeight: max(120, height - 100))
                .id(at)
                .transition(.opacity)
            }
            buttons(qs, at)
        }
        .animation(.snappy(duration: 0.25), value: step)
        .sensoryFeedback(.selection, trigger: chosen)
    }

    private func head(_ qs: [Question], _ at: Int) -> some View {
        HStack(spacing: 8) {
            if at < qs.count, let h = qs[at].header {
                WordChip(h.uppercased(), color: .attention)
            }
            Text("Claude is asking").font(.footnote).foregroundStyle(Color.dim)
            Spacer(minLength: 4)
            if qs.count > 1 {
                Text("\(at + 1)/\(qs.count)")
                    .font(.footnote.monospacedDigit())
                    .foregroundStyle(Color.dimmer)
                    .accessibilityLabel("Question \(at + 1) of \(qs.count)")
            }
            // The desktop's: a word, not a round button.
            Button {
                onAnswer(ChatDecision(allow: false, message: "The user did not answer."))
            } label: {
                Label("Skip", systemImage: "xmark")
                    .labelStyle(.titleAndIcon)
                    .font(.footnote.weight(.medium))
                    .foregroundStyle(Color.dim)
                    .frame(height: 28)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(qs.count > 1 ? "Skip these questions" : "Skip this question")
        }
    }

    private func page(_ q: Question, _ i: Int) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(q.question)
                .font(.body)
                .foregroundStyle(Color.ink)
                .fixedSize(horizontal: false, vertical: true)
            VStack(spacing: 2) {
                ForEach(Array(q.options.enumerated()), id: \.offset) { _, o in
                    OptionRow(option: o, multiSelect: q.multiSelect,
                              on: (chosen[i] ?? []).contains(o.label)) { pick(q, i, o.label) }
                }
            }
            TextField(q.options.isEmpty ? "Type your answer" : "Or type your own answer",
                      text: Binding(get: { typed[i] ?? "" },
                                    set: { typed[i] = $0; if !$0.isEmpty { chosen[i] = [] } }),
                      axis: .vertical)
                .lineLimit(1...4)
                .font(.subheadline)
                .foregroundStyle(Color.ink)
                .focused($typing)
                .submitLabel(.next)
                .onSubmit { go(questionsCount: questions.count) }
                // Under a hairline, with no box of its own, as the desktop's
                // composer is where it takes your own answer.
                .padding(.top, 12)
                .padding(.horizontal, 4)
                .overlay(alignment: .top) { Rectangle().fill(Color.line).frame(height: 0.5) }
        }
    }

    private func buttons(_ qs: [Question], _ at: Int) -> some View {
        let last = at >= qs.count - 1
        let ready = last ? qs.indices.allSatisfy { !answer($0).isEmpty } : !answer(at).isEmpty
        return HStack(spacing: 8) {
            if at > 0 {
                Button {
                    step = at - 1
                } label: {
                    Label("Previous", systemImage: "chevron.left")
                        .labelStyle(.titleAndIcon)
                        .font(.subheadline.weight(.medium))
                        .foregroundStyle(Color.ink)
                        .padding(.horizontal, 14)
                        .frame(height: 36)
                        .background(Color.surface2, in: Capsule())
                        .contentShape(Capsule())
                }
                .buttonStyle(.plain)
            }
            Spacer(minLength: 0)
            Button {
                go(questionsCount: qs.count)
            } label: {
                Text(last ? (qs.count > 1 ? "Submit Answers" : "Submit Answer") : "Next Question")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Color.accentInk)
                    .padding(.horizontal, 16)
                    .frame(height: 36)
                    .background(Color.accentColor, in: Capsule())
                    // Dimmed as the composer's send button is until there is something to send.
                    .opacity(ready ? 1 : 0.4)
                    .contentShape(Capsule())
            }
            .buttonStyle(.plain)
            .disabled(!ready)
        }
    }

    private func pick(_ q: Question, _ i: Int, _ label: String) {
        typed[i] = ""
        let now = chosen[i] ?? []
        if q.multiSelect {
            chosen[i] = now.contains(label) ? now.filter { $0 != label } : now + [label]
            return
        }
        chosen[i] = [label]
        // A choice of one is the whole answer: on to the next, once the
        // pick has been seen. The last waits for its button.
        if i < questions.count - 1 {
            Task { @MainActor in
                try? await Task.sleep(for: .milliseconds(200))
                if step == i { step = i + 1 }
            }
        }
    }

    /// On to the next question, or, on the last, the answers sent.
    private func go(questionsCount n: Int) {
        let at = min(step, max(n - 1, 0))
        guard !answer(at).isEmpty else { return }
        if at < n - 1 {
            step = at + 1
            return
        }
        guard (0..<n).allSatisfy({ !answer($0).isEmpty }) else { return }
        typing = false
        let qs = questions
        onAnswer(ChatDecision(allow: true, answers: Dictionary(qs.indices.map { (qs[$0].question, answer($0)) },
                                                               uniquingKeysWith: { a, _ in a })))
    }
}

/// One choice of a question, as the desktop lists one: a mark for whether
/// it is picked -- round where one may be picked, square where several --
/// its label, what it means, and what it would look like, where Claude drew
/// that. A row rather than a card; the one picked is tinted.
private struct OptionRow: View {
    let option: QuestionsForm.Option
    let multiSelect: Bool
    let on: Bool
    let action: () -> Void

    /// A tap rather than a button round it all: a button inside a button's
    /// label -- the copy button on a preview's code -- picked the choice too,
    /// and went on to the next question. Under a tap, a button inside is its
    /// own.
    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            mark.padding(.top, 1)
            VStack(alignment: .leading, spacing: 2) {
                Text(option.label)
                    .font(.subheadline.weight(.medium))
                    .foregroundStyle(Color.ink)
                if let d = option.description, d != option.label {
                    Text(d).font(.footnote).foregroundStyle(Color.dim)
                }
                if let p = option.preview {
                    MarkdownText(text: p)
                        .font(.footnote)
                        .padding(.top, 4)
                }
            }
            .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 6)
        .padding(.vertical, 8)
        .background(on ? Color.accentColor.opacity(0.1) : .clear,
                in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        .contentShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
        .onTapGesture(perform: action)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(on ? [.isButton, .isSelected] : .isButton)
        .accessibilityAction(.default, action)
    }

    private var mark: some View {
        let shape = multiSelect ? AnyShape(RoundedRectangle(cornerRadius: 5, style: .continuous)) : AnyShape(Circle())
        return ZStack {
            shape.fill(on ? Color.accentColor : Color.clear)
            shape.stroke(on ? Color.accentColor : Color.lineStrong, lineWidth: 1.5).padding(0.75)
            if on {
                Image(systemName: "checkmark")
                    .font(.system(size: 10, weight: .bold))
                    .foregroundStyle(Color.accentInk)
            }
        }
        .frame(width: 18, height: 18)
        .animation(.snappy(duration: 0.15), value: on)
    }
}

private struct PlanForm: View {
    let ask: Ask
    let onAnswer: (ChatDecision) -> Void
    @State private var revising = false
    @State private var message = ""
    @State private var expanded = false
    @FocusState private var typing: Bool

    var body: some View {
        Label {
            Text("Claude has a plan").foregroundStyle(Color.ink)
        } icon: {
            Image(glyph: .question).foregroundStyle(Color.attention)
        }
        .font(.subheadline.weight(.semibold))
        ScrollView {
            MarkdownText(text: ask.input["plan"]?.string ?? "")
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .frame(maxHeight: expanded ? 520 : 220)
        Button(expanded ? "Show less" : "Show more") { withAnimation { expanded.toggle() } }
            .font(.caption)
        if revising {
            HStack {
                TextField("What to change", text: $message)
                    .textFieldStyle(.roundedBorder)
                    .focused($typing)
                    .onAppear { typing = true }
                    .submitLabel(.send)
                    .onSubmit(sendBack)
                Button("Send Back", action: sendBack).prominentButton()
            }
            Button("Back") { revising = false }.font(.caption)
        } else {
            Button {
                onAnswer(ChatDecision(allow: true, mode: "acceptEdits"))
            } label: {
                Text("Approve, and accept edits").frame(maxWidth: .infinity)
            }
            .prominentButton()
            HStack {
                Button {
                    onAnswer(ChatDecision(allow: true, mode: "default"))
                } label: {
                    Text("Approve, ask for each edit").frame(maxWidth: .infinity)
                }
                Button {
                    revising = true
                } label: {
                    Text("Keep planning…").frame(maxWidth: .infinity)
                }
            }
            .buttonStyle(.bordered)
            .font(.footnote)
        }
    }

    private func sendBack() {
        let m = message.trimmingCharacters(in: .whitespacesAndNewlines)
        onAnswer(ChatDecision(allow: false, message: m.isEmpty ? "Keep planning." : m))
    }
}
