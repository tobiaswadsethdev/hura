import HuraKit
import SwiftUI

/// One ticket in full: its status (which can be moved), its fields (which
/// can be edited), its description and its comments (yours can be edited or
/// deleted), and a start into a worktree. A Jira ticket or a Fizzy card is
/// read here; the others open in the browser, as on the desktop.
struct TicketView: View {
    let task: TrackerTask
    @Binding var starting: WorkOrigin?
    @Environment(TrackersModel.self) private var trackers
    @Environment(\.openURL) private var openURL
    @State private var issue: TrackerIssue?
    @State private var transitions: [IssueTransition] = []
    @State private var error: String?
    @State private var failed: String?
    @State private var busy: String?
    @State private var draft = ""
    @State private var editing = false
    @State private var rewriting: IssueComment?
    @State private var deleting: IssueComment?

    private var stored: StoredTracker? { trackers.tracker(named: task.tracker) }
    private var readsHere: Bool { task.kind == "jira" || task.kind == "fizzy" }

    var body: some View {
        Group {
            if readsHere {
                Loaded(value: issue, error: error) { issue in content(issue) }
                    // Its documents' images are attachments of this tracker's.
                    .environment(\.docTracker, stored)
            } else {
                CanvasForm {
                    header
                    Section {
                        Button("Open in the Browser", systemImage: "safari") { openURL(URL(string: task.url)!) }
                    } footer: {
                        Text("A \(TrackerSource(kind: task.kind).kindLabel) ticket is read in the browser, as on the desktop.")
                    }
                }
            }
        }
        .navigationTitle(task.key)
        // A ticket has the whole screen; back is the way to the tabs.
        .toolbar(.hidden, for: .tabBar)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Menu {
                    Button("Start a Worktree", glyph: .start) { starting = .ticket(task) }
                    if readsHere {
                        Button("Edit Fields", systemImage: "pencil") { editing = true }
                    }
                    Button("Open in the Browser", systemImage: "safari") { openURL(URL(string: task.url)!) }
                    Button("Copy Key", systemImage: "doc.on.doc") { UIPasteboard.general.string = task.key }
                    Button("Copy Link", systemImage: "link") { UIPasteboard.general.string = task.url }
                } label: {
                    Label("More", systemImage: "ellipsis.circle")
                }
            }
        }
        .task { if readsHere { await load() } }
        .refreshable { await load() }
        .sheet(isPresented: $editing, onDismiss: { Task { await load() } }) {
            if let stored { TicketEditView(tracker: stored, key: task.key) }
        }
        .sheet(item: $rewriting) { c in
            CommentEditor(title: "Edit Comment", text: c.markdown?.text ?? "", lost: c.markdown?.lost ?? []) { text in
                change("comment:\(c.id)") { try await TrackerCore.editComment($0, key: task.key, id: c.id, markdown: text) }
            }
        }
        .confirmationDialog("Delete your comment?", isPresented: .constant(deleting != nil), titleVisibility: .visible,
                            presenting: deleting) { c in
            Button("Delete", role: .destructive) {
                deleting = nil
                change("comment:\(c.id)") { try await TrackerCore.deleteComment($0, key: task.key, id: c.id) }
            }
            Button("Cancel", role: .cancel) { deleting = nil }
        }
        .failure($failed)
    }

    /// Where it is from and what it is, on the canvas over its fields.
    private var header: some View {
        DetailHeader(overline: "\(task.key) · \(task.tracker)", title: task.title) {
            WordChip(task.status)
            WordChip(task.itemType)
        }
    }

    private func content(_ issue: TrackerIssue) -> some View {
        CanvasForm {
            DetailHeader(overline: "\(issue.key) · \(issue.tracker)", title: issue.title) {
                statusMenu(issue)
                WordChip(issue.itemType)
                if let p = issue.priority { WordChip(p) }
                Spacer(minLength: 0)
                Text(ago(issue.updated)).foregroundStyle(.dimmer)
            }
            Section {
                LabeledContent("Assignee") { personValue(issue.assignee) }
                if let r = issue.reporter { LabeledContent("Reporter") { personValue(r) } }
                if !issue.labels.isEmpty {
                    LabeledContent("Labels") {
                        HStack(spacing: 4) { ForEach(issue.labels, id: \.self) { WordChip($0) } }
                    }
                }
                if let parent = issue.parent {
                    LabeledContent("Parent") { Text("\(parent.key) \(parent.title)").lineLimit(1) }
                }
                if let due = issue.due { LabeledContent("Due", value: due) }
                ForEach(issue.custom) { f in
                    if case let .array(blocks) = f.doc, !blocks.isEmpty {
                        VStack(alignment: .leading, spacing: 4) {
                            Text(f.name).foregroundStyle(.dim)
                            DocView(blocks: f.doc)
                        }
                    } else {
                        LabeledContent(f.name, value: f.value)
                    }
                }
            }
            Section("Description") {
                DocView(blocks: issue.description)
            }
            Section {
                ForEach(issue.comments) { c in
                    VStack(alignment: .leading, spacing: 6) {
                        HStack {
                            Byline(name: c.author?.name ?? "Someone", me: c.author?.me ?? false, when: when(c.created),
                                   note: c.edited != nil ? "· edited" : nil)
                            Spacer()
                            if busy == "comment:\(c.id)" { Spinner().foregroundStyle(Color.dim) }
                        }
                        DocView(blocks: c.body)
                            .foregroundStyle(.ink)
                    }
                    .padding(.vertical, 2)
                    .swipeActions {
                        if c.author?.me == true {
                            Button("Delete", role: .destructive) { deleting = c }
                            Button("Edit") { rewriting = c }
                        }
                    }
                    // The same, where a long press finds it, as on a pull
                    // request's comments.
                    .contextMenu {
                        if c.author?.me == true {
                            Button("Edit", systemImage: "pencil") { rewriting = c }
                            Button("Delete", systemImage: "trash", role: .destructive) { deleting = c }
                        }
                    }
                }
                CommentBox(prompt: "Add a comment (Markdown)", text: $draft, busy: busy == "comment") {
                    let text = draft
                    change("comment") {
                        try await TrackerCore.comment($0, key: task.key, markdown: text)
                        await MainActor.run { draft = "" }
                    }
                }
            } header: {
                Text(issue.commentsTotal > issue.comments.count
                     ? "Comments · latest \(issue.comments.count) of \(issue.commentsTotal)"
                     : "Comments · \(issue.comments.count)")
            }
        }
    }

    /// Its status as a chip that moves it: a menu of where it can go.
    private func statusMenu(_ issue: TrackerIssue) -> some View {
        Menu {
            ForEach(transitions) { t in
                Button(t.name == t.to ? t.to : "\(t.name) → \(t.to)") {
                    change("status") { try await TrackerCore.transition($0, key: task.key, id: t.id) }
                }
            }
        } label: {
            HStack(spacing: 4) {
                Text(issue.status)
                if busy == "status" {
                    Spinner().foregroundStyle(Color.dim)
                } else if !transitions.isEmpty {
                    Image(systemName: "chevron.up.chevron.down").font(.caption2.weight(.semibold))
                }
            }
            .font(.caption.weight(.medium))
            .foregroundStyle(.ink)
            .padding(.horizontal, 8)
            .padding(.vertical, 3)
            .background(Color.surface2, in: Capsule())
            .overlay(Capsule().strokeBorder(Color.line, lineWidth: 1))
        }
        .disabled(transitions.isEmpty)
        .accessibilityLabel("Status: \(issue.status)")
        .accessibilityHint(transitions.isEmpty ? "" : "Moves the ticket")
    }

    private func personValue(_ p: IssuePerson?) -> some View {
        HStack(spacing: 6) {
            if let p {
                ProjectMonogram(name: p.name, size: 18)
                Text(person(p)).lineLimit(1)
            } else {
                Text("Unassigned")
            }
        }
    }

    private func person(_ p: IssuePerson) -> String { p.me ? "\(p.name) (you)" : p.name }

    private func when(_ iso: String?) -> String {
        guard let iso, let d = ISO8601DateFormatter.lenient(iso) else { return iso ?? "" }
        return d.formatted(.relative(presentation: .named))
    }

    private func load() async {
        guard let stored else {
            error = "No tracker called \(task.tracker) in your account."
            return
        }
        do {
            async let t = try? TrackerCore.transitions(stored, key: task.key)
            issue = try await TrackerCore.issue(stored, key: task.key)
            transitions = await t ?? []
            error = nil
        } catch {
            self.error = error.userMessage
        }
    }

    /// One change, then the ticket read again: the answer to a change is
    /// whether it worked, and the ticket says what it now is.
    private func change(_ key: String, _ work: @escaping (StoredTracker) async throws -> Void) {
        guard let stored else { return }
        busy = key
        Task {
            defer { busy = nil }
            do {
                try await work(stored)
                await load()
                await trackers.refresh()
            } catch {
                failed = error.userMessage
            }
        }
    }
}

extension ISO8601DateFormatter {
    /// Trackers write their times with and without fractions of a second.
    static func lenient(_ s: String) -> Date? {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        if let d = f.date(from: s) { return d }
        f.formatOptions = [.withInternetDateTime]
        if let d = f.date(from: s) { return d }
        // Jira: 2026-10-30T21:00:00.000+0100
        let j = DateFormatter()
        j.locale = Locale(identifier: "en_US_POSIX")
        j.dateFormat = "yyyy-MM-dd'T'HH:mm:ss.SSSZ"
        return j.date(from: s)
    }
}

/// Writing a comment in Markdown, and what converting it would lose.
struct CommentEditor: View {
    let title: String
    @State var text: String
    let lost: [String]
    let save: (String) -> Void
    @Environment(\.dismiss) private var dismiss

    init(title: String, text: String, lost: [String], save: @escaping (String) -> Void) {
        self.title = title
        _text = State(initialValue: text)
        self.lost = lost
        self.save = save
    }

    var body: some View {
        NavigationStack {
            CanvasForm {
                TextField("Markdown", text: $text, axis: .vertical).lineLimit(5...20)
                if !lost.isEmpty {
                    Section {
                        Text("Saving loses what Markdown can't say: \(lost.joined(separator: ", ")).")
                            .font(.caption).foregroundStyle(Color.warn)
                    }
                }
            }
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") {
                        save(text)
                        dismiss()
                    }
                    .disabled(text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
        }
    }
}

extension EnvironmentValues {
    /// The tracker a document's images are attachments of. Without one, an
    /// image is named rather than shown.
    @Entry var docTracker: StoredTracker?
}

/// An image in a ticket's text, fetched through the core with the tracker's
/// token. Each one once per launch: the same screenshot is quoted in comment
/// after comment.
struct DocImage: View {
    let tracker: StoredTracker
    let id: String
    let name: String
    @State private var image: UIImage?
    @State private var failed = false

    @MainActor private static var cache: [String: UIImage] = [:]

    var body: some View {
        Group {
            if let image {
                Image(uiImage: image)
                    .resizable()
                    .scaledToFit()
                    .frame(maxWidth: image.size.width)
                    .clipShape(RoundedRectangle(cornerRadius: 6))
                    .accessibilityLabel(name)
            } else if failed {
                Label("\(name) (not read)", systemImage: "photo").font(.caption).foregroundStyle(.dim)
            } else {
                Label(name, systemImage: "photo").font(.caption).foregroundStyle(.dim)
            }
        }
        .task(id: id) { await load() }
    }

    private func load() async {
        let key = "\(tracker.source.name)\u{0}\(id)"
        if let cached = Self.cache[key] {
            image = cached
            return
        }
        guard let data = try? await TrackerCore.image(tracker, id: id), let loaded = UIImage(data: data) else {
            failed = true
            return
        }
        Self.cache[key] = loaded
        image = loaded
    }
}

/// hura-core's reading of a Jira document: paragraphs, headings, lists, code,
/// quotes, panels, tables. Drawn plainly; what has no form here says what it
/// was.
struct DocView: View {
    let blocks: JSONValue
    @Environment(\.docTracker) private var tracker

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if case let .array(list) = blocks, !list.isEmpty {
                ForEach(Array(list.enumerated()), id: \.offset) { _, b in block(b) }
            } else {
                Text("Nothing written").foregroundStyle(.dim)
            }
        }
    }

    private func block(_ b: JSONValue) -> AnyView {
        switch b["type"]?.string {
        case "paragraph":
            return AnyView(inline(b["content"]).font(.callout))
        case "heading":
            let level = number(b["level"]) ?? 2
            return AnyView(inline(b["content"]).font(level <= 2 ? .headline : .subheadline.weight(.semibold)))
        case "list":
            let ordered = b["ordered"]?.bool ?? false
            let start = number(b["start"]) ?? 1
            guard case let .array(items)? = b["items"] else { return AnyView(EmptyView()) }
            return AnyView(VStack(alignment: .leading, spacing: 4) {
                ForEach(Array(items.enumerated()), id: \.offset) { i, item in
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        if let checked = item["checked"]?.bool {
                            Image(systemName: checked ? "checkmark.square" : "square")
                        } else {
                            Text(ordered ? "\(start + i)." : "•")
                        }
                        DocView(blocks: item["content"] ?? .array([]))
                    }
                }
            })
        case "code":
            return AnyView(Text(b["text"]?.string ?? "")
                .font(.caption.monospaced())
                .padding(8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Color.sunken, in: RoundedRectangle(cornerRadius: Radius.control, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: Radius.control, style: .continuous).strokeBorder(Color.line, lineWidth: 1)))
        case "quote", "panel":
            return AnyView(HStack(spacing: 8) {
                Rectangle().fill(Color.lineStrong).frame(width: 3)
                DocView(blocks: b["content"] ?? .array([]))
            })
        case "expand":
            return AnyView(DisclosureGroup(b["title"]?.string ?? "More") {
                DocView(blocks: b["content"] ?? .array([]))
            })
        case "rule":
            return AnyView(Divider())
        case "table":
            guard case let .array(rows)? = b["rows"] else { return AnyView(EmptyView()) }
            return AnyView(VStack(alignment: .leading, spacing: 4) {
                ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
                    if case let .array(cells) = row {
                        HStack(alignment: .top) {
                            ForEach(Array(cells.enumerated()), id: \.offset) { _, cell in
                                DocView(blocks: cell["content"] ?? .array([]))
                                    .fontWeight(cell["header"]?.bool == true ? .semibold : .regular)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                            }
                        }
                        Divider()
                    }
                }
            })
        case "attachment":
            let name = b["name"]?.string ?? "attachment"
            if let id = b["image"]?.string, let tracker {
                return AnyView(DocImage(tracker: tracker, id: id, name: name))
            }
            return AnyView(Label(name, systemImage: "paperclip").font(.caption))
        case "card":
            let url = b["url"]?.string ?? ""
            return AnyView(Link(url, destination: URL(string: url) ?? URL(string: "about:blank")!).font(.caption))
        default:
            return AnyView(EmptyView())
        }
    }

    private func number(_ v: JSONValue?) -> Int? {
        if case let .number(n)? = v { Int(n) } else { nil }
    }

    /// Inline runs as one Text, with what each carries.
    private func inline(_ content: JSONValue?) -> Text {
        guard case let .array(runs)? = content else { return Text("") }
        var out = AttributedString()
        for r in runs {
            var piece: AttributedString
            switch r["type"]?.string {
            case "text":
                piece = AttributedString(r["text"]?.string ?? "")
                if r["bold"]?.bool == true { piece.inlinePresentationIntent = .stronglyEmphasized }
                if r["italic"]?.bool == true { piece.inlinePresentationIntent = (piece.inlinePresentationIntent ?? []).union(.emphasized) }
                if r["code"]?.bool == true { piece.inlinePresentationIntent = (piece.inlinePresentationIntent ?? []).union(.code) }
                if r["strike"]?.bool == true { piece.strikethroughStyle = .single }
                if r["underline"]?.bool == true { piece.underlineStyle = .single }
                if let href = r["href"]?.string, let url = URL(string: href) { piece.link = url }
            case "mention": piece = AttributedString("@\(r["name"]?.string ?? "")")
            case "emoji", "status": piece = AttributedString(r["text"]?.string ?? "")
            case "date":
                if case let .number(at)? = r["at"] {
                    piece = AttributedString(Date(timeIntervalSince1970: at).formatted(date: .abbreviated, time: .omitted))
                } else {
                    piece = AttributedString("")
                }
            case "break": piece = AttributedString("\n")
            default: piece = AttributedString("")
            }
            out += piece
        }
        return Text(out)
    }
}
