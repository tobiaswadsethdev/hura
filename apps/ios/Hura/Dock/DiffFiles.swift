import HuraKit
import SwiftUI

// Every changed file one after another in one scroll, as GitHub's app shows
// them: each under a header that stays at the top while its diff is read and
// folds the file shut when tapped, each diff read when it is first scrolled
// to, and a tree of the files to go to one. What a pull request's changes
// (`PullChangesView`) and a session's (`SessionChangesView`) both are; what
// each adds -- threads and a review, or remarks for the agent and staging --
// is theirs.

/// The two sides of each file, once read, by a key its screen gives: a file
/// scrolled away from and back to is not read again. A pull request's are
/// kept for the app's life, since its commits do not change under it; a
/// session's for its screen's, since its working copy does.
@MainActor
final class DiffSides {
    /// A pull request's, for every screen of one.
    static let pulls = DiffSides()

    private var sides: [String: FileDiff] = [:]

    subscript(key: String) -> FileDiff? {
        get { sides[key] }
        set { sides[key] = newValue }
    }

    func forget() { sides.removeAll() }
}

/// The scroll the files are in. `content` is a file's diff, given the
/// screen's width for a wrapped one to be as wide as; `jump` brings a file to
/// the top, opening it if it was folded.
///
/// A file folded from its header while the header is stuck at the top, part
/// way down a long diff, would leave the scroll where it was: somewhere in
/// the files after it, with its header far above. It is kept where it was
/// instead, with the next file straight under it, as on the desktop.
struct DiffFilesScroll<Header: View, Content: View, Footer: View>: View {
    let paths: [String]
    @Binding var collapsed: Set<String>
    @Binding var jump: String?
    @ViewBuilder var header: (String) -> Header
    @ViewBuilder var content: (String, CGFloat) -> Content
    @ViewBuilder var footer: Footer
    @State private var places = Places()
    @State private var position = ScrollPosition()

    /// Where each header ends and each diff starts in the scroll, and how far
    /// it is scrolled, as last laid out: a diff that starts above the end of
    /// its header has gone that far under it, and the header is stuck. Not
    /// observed, as nothing is drawn from it.
    private final class Places {
        var headerEnds: [String: CGFloat] = [:]
        var diffStarts: [String: CGFloat] = [:]
        var offset: CGFloat = 0

        /// How far the file's diff has gone under its stuck header; nil when
        /// it has not.
        func under(_ path: String) -> CGFloat? {
            guard let end = headerEnds[path], let start = diffStarts[path], start < end - 1 else { return nil }
            return end - start
        }
    }

    var body: some View {
        GeometryReader { box in
            ScrollViewReader { reader in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0, pinnedViews: [.sectionHeaders]) {
                        ForEach(paths, id: \.self) { path in
                            Section {
                                if !collapsed.contains(path) {
                                    content(path, box.size.width)
                                        .onGeometryChange(for: CGFloat.self) { $0.frame(in: .named(Self.space)).minY } action: {
                                            places.diffStarts[path] = $0
                                        }
                                }
                            } header: {
                                header(path)
                                    .onGeometryChange(for: CGFloat.self) { $0.frame(in: .named(Self.space)).maxY } action: {
                                        places.headerEnds[path] = $0
                                    }
                                    .id(path)
                            }
                        }
                        footer
                    }
                    // Room to read the last lines past what floats over them.
                    .padding(.bottom, 80)
                }
                .coordinateSpace(name: Self.space)
                .scrollPosition($position)
                .onScrollGeometryChange(for: CGFloat.self) { $0.contentOffset.y } action: { _, y in
                    places.offset = y
                }
                // Back by as far as the diff had gone under its header, which
                // puts the header where it would be with the diff folded.
                // Not `scrollTo` its id: a stuck header is always at the top,
                // and asking for it there lays the stack out without end.
                .onChange(of: collapsed) { before, now in
                    let folded = now.subtracting(before)
                    let under = paths.lazy.filter { folded.contains($0) }.compactMap { places.under($0) }.first
                    for path in folded { places.diffStarts[path] = nil }
                    if let under { position.scrollTo(y: places.offset - under) }
                }
                .onChange(of: jump, initial: true) { _, path in
                    guard let path else { return }
                    collapsed.remove(path)
                    // After a moment when it is the first: the stack is laid
                    // out as the screen opens, and a scroll before that is lost.
                    Task { @MainActor in
                        try? await Task.sleep(for: .milliseconds(150))
                        withAnimation { reader.scrollTo(path, anchor: .top) }
                    }
                    jump = nil
                }
            }
        }
    }
}

extension DiffFilesScroll {
    private static var space: String { "diff-files" }
}

extension DiffFilesScroll where Footer == EmptyView {
    init(paths: [String], collapsed: Binding<Set<String>>, jump: Binding<String?>,
         @ViewBuilder header: @escaping (String) -> Header,
         @ViewBuilder content: @escaping (String, CGFloat) -> Content) {
        self.init(paths: paths, collapsed: collapsed, jump: jump, header: header, content: content) { EmptyView() }
    }
}

/// A file's header: folds it when tapped, says how much it changes, and has
/// the rest in its menu. `extras` goes before the counts: a pull request's
/// threads on the file. A path too long for the width scrolls sideways, as
/// in GitHub's app, opened at its end, where the file's name is.
///
/// `viewed`, where it is given, is GitHub's tick: a circle at the end that
/// marks the file as read, which folds it.
struct DiffFileHeader<Extras: View, Actions: View>: View {
    let path: String
    let shut: Bool
    var additions: Int?
    var deletions: Int?
    var fill: Color = .surface
    var viewed: Bool? = nil
    var onViewed: () -> Void = {}
    let toggle: () -> Void
    @ViewBuilder var extras: Extras
    @ViewBuilder var actions: Actions

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: "chevron.down")
                .font(.footnote.weight(.semibold))
                .rotationEffect(.degrees(shut ? -90 : 0))
                .foregroundStyle(.dim)
                .frame(width: 16)
            // The new path alone: an old one in front would push its name
            // out of sight.
            ScrollView(.horizontal, showsIndicators: false) {
                Text(barePath(path))
                    .font(.footnote.monospaced())
                    .foregroundStyle(.ink)
                    .lineLimit(1)
                    .fixedSize()
            }
            .defaultScrollAnchor(.trailing, for: .initialOffset)
            .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
            .frame(maxWidth: .infinity, alignment: .leading)
            extras
            if let a = additions, let d = deletions {
                (Text("+\(a)").foregroundStyle(Color.ok) + Text(" −\(d)").foregroundStyle(Color.bad))
                    .font(.caption.monospacedDigit())
            }
            Menu {
                actions
            } label: {
                Image(systemName: "ellipsis")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(.dim)
                    .frame(width: 28, height: 28)
                    .contentShape(Rectangle())
            }
            .accessibilityLabel("More")
            if let viewed {
                Button(action: onViewed) {
                    Image(systemName: viewed ? "checkmark.circle.fill" : "circle")
                        .font(.body)
                        .foregroundStyle(viewed ? Color.ok : Color.dim)
                        .frame(width: 28, height: 28)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Viewed")
                .accessibilityAddTraits(viewed ? .isSelected : [])
            }
        }
        .padding(.leading, 14)
        .padding(.trailing, 8)
        .padding(.vertical, 8)
        // Its own, and no further: a colour's background reaches into the
        // safe area by default, and a header at the top of a screen filled
        // the bar above it, where the canvas's glow is.
        .background(fill, ignoresSafeAreaEdges: [])
        .overlay(alignment: .bottom) { Rectangle().fill(Color.line).frame(height: 1) }
        .contentShape(Rectangle())
        .onTapGesture(perform: toggle)
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isHeader)
        .accessibilityValue(shut ? "Collapsed" : "Expanded")
    }
}

/// One file's diff among the rest: read when it is first scrolled to (or
/// `reload` changes), as wide as its longest line and scrolled sideways on
/// its own, or wrapped. `below` draws what goes under a line, `tap` is a tap
/// on one; `counted` hears how many lines it adds and removes, once it knows.
struct DiffFileSection<Below: View>: View {
    let key: String
    let path: String
    let sides: DiffSides
    /// The screen's width, which a wrapped diff is as wide as.
    let width: CGFloat
    let hideWhitespace: Bool
    var reload = 0
    /// What a file with no lines to show says: renamed, or empty.
    var empty = "Nothing in it to show."
    var fill: Color = .sunken
    let load: () async throws -> FileDiff
    var tap: ((UnifiedDiff.Line) -> Void)?
    var counted: ((Int, Int) -> Void)?
    @ViewBuilder var below: (UnifiedDiff.Line, DiffLayout) -> Below
    @State private var read: FileDiff?
    @State private var model: DiffModel?
    @State private var error: String?
    @State private var unfolded: Set<Int> = []
    @AppStorage("diff.wrap") private var wrap = false
    @AppStorage("diff.fontSize") private var fontSize: Double = 12

    var body: some View {
        Group {
            if let error {
                note(error, color: Color.bad)
            } else if read?.binary == true {
                note("A binary file: there's no diff to show.")
            } else if let model {
                if model.all.isEmpty { note(empty) } else { lines(model) }
            } else {
                Sprout(size: Sprout.section).foregroundStyle(Color.dim).frame(maxWidth: .infinity).padding()
            }
        }
        .background(fill)
        .task(id: "\(key) \(hideWhitespace) \(reload)") { await fetch() }
    }

    @ViewBuilder
    private func lines(_ model: DiffModel) -> some View {
        let layout = DiffLayout(diff: model.all, size: fontSize, wrap: wrap, viewport: width)
        let rows = VStack(alignment: .leading, spacing: 0) {
            DiffRows(model: model, layout: layout, unfolded: $unfolded, tap: tap, below: below)
        }
        .frame(width: layout.width, alignment: .leading)
        .font(.system(size: fontSize, design: .monospaced))
        // Straight under the header, and a little room under the last line
        // before the next file's.
        .padding(.bottom, 4)
        if wrap {
            rows
        } else {
            ScrollView(.horizontal, showsIndicators: false) { rows }
        }
    }

    private func note(_ text: String, color: Color = .dim) -> some View {
        Text(text)
            .font(.footnote)
            .foregroundStyle(color)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(14)
    }

    private func fetch() async {
        do {
            let d: FileDiff
            if let seen = sides[key] {
                d = seen
            } else {
                d = try await load()
                sides[key] = d
            }
            let made = DiffModel(original: d.original, modified: d.modified, hideWhitespace: hideWhitespace,
                                 syntax: read?.original == d.original && read?.modified == d.modified
                                     ? model?.syntax : nil)
            model = made
            read = d
            error = nil
            unfolded = []
            counted?(made.all.filter { $0.kind == .added }.count, made.all.filter { $0.kind == .removed }.count)
            if model?.syntax == nil {
                model?.syntax = await DiffSyntax.of(original: d.original, modified: d.modified, path: path)
            }
        } catch {
            self.error = error.userMessage
        }
    }
}

extension DiffFileSection where Below == EmptyView {
    init(key: String, path: String, sides: DiffSides, width: CGFloat, hideWhitespace: Bool,
         load: @escaping () async throws -> FileDiff) {
        self.init(key: key, path: path, sides: sides, width: width, hideWhitespace: hideWhitespace, load: load,
                  below: { _, _ in EmptyView() })
    }
}

/// The files as a tree of their folders, to go to one of them.
struct ChangedFileList: View {
    let files: [PullFile]
    /// How many files there are: a forge's count where it has one.
    let count: Int?
    let go: (String) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var closed: Set<String> = []

    var body: some View {
        NavigationStack {
            List {
                ForEach(pullFileRows(pullFileTree(files), closed: closed)) { row in
                    Group {
                        if let f = row.node.file {
                            Button { go(f.path) } label: {
                                HStack {
                                    ChangeRow(file: ChangedFile(path: f.path, change: f.change), showsFolder: false)
                                    Spacer()
                                    if let a = f.additions, let d = f.deletions {
                                        (Text("+\(a)").foregroundStyle(Color.ok) + Text(" −\(d)").foregroundStyle(Color.bad))
                                            .font(.caption.monospacedDigit())
                                    }
                                }
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                        } else {
                            folder(row.node)
                        }
                    }
                    .padding(.leading, CGFloat(row.depth) * 14)
                    .listRowBackground(Color.surface)
                }
            }
            .canvasBackground()
            .navigationTitle(count.map { $0 == 1 ? "1 File" : "\($0) Files" } ?? "Files")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
            }
        }
        .presentationDetents([.medium, .large])
    }

    private func folder(_ node: PullFileNode) -> some View {
        let open = !closed.contains(node.path)
        return Button {
            if open { closed.insert(node.path) } else { closed.remove(node.path) }
        } label: {
            HStack(spacing: 6) {
                Image(systemName: "chevron.right")
                    .font(.caption2.weight(.semibold))
                    .rotationEffect(.degrees(open ? 90 : 0))
                    .foregroundStyle(.dim)
                    .frame(width: 16)
                Image(glyph: .folder).foregroundStyle(.dim)
                Text(node.name).font(.callout).foregroundStyle(.ink).lineLimit(1).truncationMode(.head)
                Spacer()
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Folder \(node.name)")
        .accessibilityValue(open ? "Expanded" : "Collapsed")
    }
}
