import HuraKit
import SwiftUI

/// Both sides of a file as one column, worked out once: every line, folded
/// or not, the runs of unchanged ones folded, and the part of each edited
/// line that changed.
struct DiffModel {
    /// Where Settings keeps whether lines that differ only in their spaces
    /// and tabs are left out of a diff. On unless turned off, as on the
    /// desktop (`diffHideWhitespace`).
    static let hideWhitespaceKey = "diff.hideWhitespace"

    let all: [UnifiedDiff.Line]
    let pieces: [UnifiedDiff.Piece]
    let spans: [String: Range<Int>]
    /// Its code's colours, once highlight.js has them: drawn plain until then.
    var syntax: DiffSyntax?

    /// `hideWhitespace` is Settings' Hide Whitespace Changes. `syntax` is the
    /// same two sides' colours, when they are compared again.
    init(original: String, modified: String, hideWhitespace: Bool, syntax: DiffSyntax? = nil) {
        all = UnifiedDiff.lines(original: original, modified: modified, hideWhitespace: hideWhitespace)
        pieces = UnifiedDiff.pieces(all)
        spans = UnifiedDiff.changedSpans(all)
        self.syntax = syntax
    }

    /// A file on its own, with nothing to compare it with: every line, none
    /// folded away, numbered once. A file's screen draws it with a diff's
    /// rows, so it reads as its diffs do.
    init(file text: String) {
        all = UnifiedDiff.plain(text)
        pieces = all.isEmpty ? [] : [.lines(all)]
        spans = [:]
    }

    /// How many lines it adds, and removes: what a file's header says.
    var added: Int { all.filter { $0.kind == .added }.count }
    var removed: Int { all.filter { $0.kind == .removed }.count }

    /// The first line of each run of changes on screen, to step between.
    var changes: [String] {
        var out: [String] = []
        var previous: UnifiedDiff.Line.Kind = .same
        for piece in pieces {
            guard case let .lines(lines) = piece else { previous = .same; continue }
            for line in lines {
                if line.kind != .same, previous == .same { out.append(line.id) }
                previous = line.kind
            }
        }
        return out
    }

    /// The change after (or before) `from`, for the previous and next buttons.
    func step(_ by: Int, from: String?) -> String? {
        let all = changes
        guard !all.isEmpty else { return nil }
        let at = from.flatMap { all.firstIndex(of: $0) } ?? (by > 0 ? -1 : all.count)
        return all[min(max(at + by, 0), all.count - 1)]
    }
}

/// A screen of one file's title, as Files Changed has its own: the name, and
/// under it, quieter, what is compared or how much is shown.
struct DiffTitle: ToolbarContent {
    let title: String
    let under: String?

    var body: some ToolbarContent {
        ToolbarItem(placement: .principal) {
            VStack(spacing: 1) {
                Text(title).font(.headline).foregroundStyle(.ink).lineLimit(1)
                if let under {
                    Text(under).font(.caption).foregroundStyle(.dim).lineLimit(1).truncationMode(.head)
                }
            }
        }
    }
}

/// Wrap Lines and the text size, for a diff's menu. Remembered across every
/// diff, the session's and a pull request's alike.
struct DiffStyleMenu: View {
    @AppStorage("diff.wrap") private var wrap = false
    @AppStorage("diff.fontSize") private var fontSize: Double = 12

    var body: some View {
        Toggle("Wrap Lines", isOn: $wrap)
        Section("Text Size") {
            Button("Larger", systemImage: "textformat.size.larger") { fontSize = min(fontSize + 1, 20) }
                .disabled(fontSize >= 20)
            Button("Smaller", systemImage: "textformat.size.smaller") { fontSize = max(fontSize - 1, 8) }
                .disabled(fontSize <= 8)
        }
    }
}

/// The measures a diff is drawn to, in the font it is drawn in.
struct DiffLayout {
    var gutter: CGFloat
    var width: CGFloat
    var char: CGFloat
    /// Whether there is an old side and a new one to number. A new file has
    /// no old line numbers and a deleted one no new ones, and an empty column
    /// for them is room taken for nothing.
    var old: Bool
    var new: Bool

    init(diff lines: [UnifiedDiff.Line], size: CGFloat, wrap: Bool, viewport: CGFloat) {
        char = ("M" as NSString).size(withAttributes: [.font: UIFont.monospacedSystemFont(ofSize: size, weight: .regular)]).width
        let digits = String(lines.map { max($0.old ?? 0, $0.new ?? 0) }.max() ?? 0).count
        gutter = CGFloat(max(digits, 2)) * char + 6
        old = lines.isEmpty || lines.contains { $0.old != nil }
        new = lines.isEmpty || lines.contains { $0.new != nil }
        let longest = lines.map { DiffLayout.shown($0.text).count }.max() ?? 0
        let text = CGFloat(longest + 2) * char
        let gutters = CGFloat((old ? 1 : 0) + (new ? 1 : 0)) * gutter
        width = wrap ? viewport : max(viewport, gutters + 2 * char + text + 12)
    }

    /// Where a line's text starts, for what is drawn under it.
    var indent: CGFloat { gutters + 2 * char }

    private var gutters: CGFloat { CGFloat((old ? 1 : 0) + (new ? 1 : 0)) * gutter }

    /// Tabs as four spaces: a monospaced column is only as good as every
    /// character being one wide.
    static func shown(_ text: String) -> String {
        text.replacingOccurrences(of: "\t", with: "    ")
    }
}

/// A diff in one column: both line numbers, the line, its colour run to the
/// edge, and the part of an edited line that changed. It scrolls sideways or
/// wraps, folds long runs of unchanged lines, and scrolls to `jump`. `below`
/// draws what goes under a line (the review's remarks); `tap` is a tap on one.
struct DiffLines<Below: View>: View {
    let model: DiffModel
    @Binding var jump: String?
    /// Behind the lines, and only them: the canvas stays under the bar above
    /// them and the room below, as it does among a pull request's files.
    var fill: Color = .sunken
    var tap: ((UnifiedDiff.Line) -> Void)?
    @ViewBuilder var below: (UnifiedDiff.Line, DiffLayout) -> Below
    @State private var unfolded: Set<Int> = []
    @AppStorage("diff.wrap") private var wrap = false
    @AppStorage("diff.fontSize") private var fontSize: Double = 12

    var body: some View {
        GeometryReader { box in
            let layout = DiffLayout(diff: model.all, size: fontSize, wrap: wrap, viewport: box.size.width)
            ScrollViewReader { reader in
                ScrollView(wrap ? .vertical : [.vertical, .horizontal]) {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        DiffRows(model: model, layout: layout, unfolded: $unfolded, tap: tap, below: below)
                    }
                    // A width the rows can fill: the longest line's when it
                    // scrolls sideways, the screen's when it wraps. Without
                    // one a lazy stack is as wide as what it has drawn so far,
                    // and nothing scrolls.
                    .frame(width: layout.width, alignment: .leading)
                    .font(.system(size: fontSize, design: .monospaced))
                    // Straight under the file's header, as among a pull
                    // request's files.
                    .padding(.bottom, 4)
                    .background(fill)
                }
                .defaultScrollAnchor(.topLeading)
                .onChange(of: jump) { _, target in
                    guard let target else { return }
                    show(target, reader)
                }
                // One asked for before this was drawn, as a diff opened at a
                // draft's line is: after a moment, for the stack to be laid out.
                .task {
                    guard let jump else { return }
                    try? await Task.sleep(for: .milliseconds(250))
                    show(jump, reader)
                }
            }
        }
    }

    /// Scroll to a line, opening the run of unchanged lines it is folded in.
    private func show(_ target: String, _ reader: ScrollViewProxy) {
        if let i = model.all.firstIndex(where: { $0.id == target }) {
            for case let .folded(count, from) in model.pieces where (from..<(from + count)).contains(i) {
                unfolded.insert(from)
            }
        }
        Task { @MainActor in
            withAnimation { reader.scrollTo(target, anchor: UnitPoint(x: 0, y: 0.2)) }
        }
    }
}

/// A diff's rows, for a stack to hold: one file's own screen holds them in a
/// scroll of its own, and a pull request's changes hold every file's in one.
struct DiffRows<Below: View>: View {
    let model: DiffModel
    let layout: DiffLayout
    /// The runs of unchanged lines opened, by where each starts.
    @Binding var unfolded: Set<Int>
    var tap: ((UnifiedDiff.Line) -> Void)?
    @ViewBuilder var below: (UnifiedDiff.Line, DiffLayout) -> Below
    @AppStorage("diff.wrap") private var wrap = false

    var body: some View {
        ForEach(model.pieces) { piece in
            switch piece {
            case let .lines(lines):
                ForEach(lines) { line in row(line) }
            case let .folded(count, from):
                if unfolded.contains(from) {
                    ForEach(model.all[from..<(from + count)]) { line in row(line) }
                } else {
                    Button("⋯ \(count) unchanged line\(count == 1 ? "" : "s")") { unfolded.insert(from) }
                        .font(.caption)
                        .padding(.vertical, 6)
                        .padding(.leading, 10)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(Color.secondary.opacity(0.08))
                }
            }
        }
    }

    private func attributed(_ line: UnifiedDiff.Line) -> AttributedString {
        let text = DiffLayout.shown(line.text)
        var out = text.isEmpty ? AttributedString(" ")
            : model.syntax?.runs(line).map { AttributedString($0, tabs: DiffLayout.shown) } ?? AttributedString(text)
        // The span is in the line's own characters; a tab before it moves it.
        if let span = model.spans[line.id], !line.text.contains("\t"), span.upperBound <= text.count, !span.isEmpty {
            let lower = out.index(out.startIndex, offsetByCharacters: span.lowerBound)
            let upper = out.index(out.startIndex, offsetByCharacters: span.upperBound)
            out[lower..<upper].backgroundColor = line.kind == .added ? Color.ok.opacity(0.4) : Color.bad.opacity(0.4)
        }
        return out
    }

    @ViewBuilder
    private func row(_ line: UnifiedDiff.Line) -> some View {
        HStack(alignment: .top, spacing: 0) {
            if layout.old {
                Text(line.old.map(String.init) ?? "").frame(width: layout.gutter, alignment: .trailing).foregroundStyle(.tertiary)
            }
            if layout.new {
                Text(line.new.map(String.init) ?? "").frame(width: layout.gutter, alignment: .trailing).foregroundStyle(.tertiary)
            }
            Text(line.kind == .added ? "+" : line.kind == .removed ? "-" : " ")
                .foregroundStyle(line.kind == .added ? Color.ok : line.kind == .removed ? Color.bad : .secondary)
                .frame(width: layout.char * 2)
            Text(attributed(line))
                .fixedSize(horizontal: !wrap, vertical: true)
                .frame(maxWidth: wrap ? .infinity : nil, alignment: .leading)
        }
        .padding(.vertical, 1)
        .padding(.trailing, 8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(line.kind == .added ? Color.ok.opacity(0.15) : line.kind == .removed ? Color.bad.opacity(0.15) : .clear)
        .contentShape(Rectangle())
        .id(line.id)
        .onTapGesture { tap?(line) }
        below(line, layout)
    }
}

extension DiffLines where Below == EmptyView {
    init(model: DiffModel, jump: Binding<String?>) {
        self.init(model: model, jump: jump, tap: nil) { _, _ in EmptyView() }
    }
}
