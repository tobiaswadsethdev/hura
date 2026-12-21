import HuraKit
import SwiftUI

/// One directory of the working copy. Every listing is an exec into the
/// sandbox, so the tree is read a directory at a time, as it is opened.
struct DirView: View {
    let server: Server
    let name: String
    let path: String
    @State private var dir: Dir?
    @State private var error: String?

    var body: some View {
        Loaded(value: dir, error: error, canvas: false) { dir in
            List {
                Group {
                    if dir.entries.isEmpty {
                        Text("Empty").foregroundStyle(.secondary)
                    }
                    ForEach(sorted(dir.entries), id: \.self) { e in
                        let full = path.isEmpty ? e.name : "\(path)/\(e.name)"
                        NavigationLink {
                            Group {
                                if e.dir {
                                    // A screen of its own, so a canvas of its
                                    // own: in the dock, the dock's.
                                    DirView(server: server, name: name, path: full)
                                        .navigationTitle(e.name)
                                        .navigationBarTitleDisplayMode(.inline)
                                        .groveCanvas()
                                } else {
                                    FileView(server: server, name: name, path: full)
                                }
                            }
                            // Pushed over a session, which hides the tabs.
                            .toolbar(.hidden, for: .tabBar)
                        } label: {
                            Label(e.name, glyph: e.dir ? .folder : icon(e.name))
                        }
                        .contextMenu {
                            DownloadButton(path: full, folder: e.dir)
                            Button("Copy Path", systemImage: "doc.on.doc") { UIPasteboard.general.string = full }
                        }
                    }
                    if path.isEmpty { DownloadPathRow() }
                }
                .listRowBackground(Color.clear)
            }
            .listStyle(.plain)
            // On the dock's canvas (`DockView`), not the system's background.
            .scrollContentBackground(.hidden)
        }
        .refreshable { await load() }
        .task { await load() }
        .downloads(server: server, name: name)
    }

    private func sorted(_ entries: [Dir.Entry]) -> [Dir.Entry] {
        entries.sorted { ($0.dir ? 0 : 1, $0.name.lowercased()) < ($1.dir ? 0 : 1, $1.name.lowercased()) }
    }

    private func load() async {
        do {
            dir = try await server.api.files(name, path: path)
            error = nil
        } catch {
            self.error = error.userMessage
        }
    }
}

func icon(_ file: String) -> Glyph {
    switch (file as NSString).pathExtension.lowercased() {
    case "md", "txt": .fileText
    case "json", "toml", "yaml", "yml", "lock": .fileConfig
    case "png", "jpg", "jpeg", "gif", "svg", "webp": .fileImage
    default: .file
    }
}

/// A file of the working copy, read-only: the agent owns it.
struct FileView: View {
    let server: Server
    let name: String
    let path: String
    @State private var file: FileText?
    /// Its text as a diff's rows draw it, once read.
    @State private var model: DiffModel?
    @State private var error: String?
    /// Folded shut from its header, as a diff's file is.
    @State private var shut = false

    var body: some View {
        Loaded(value: file, error: error, canvas: false) { file in
            if let image = file.image {
                ScrollView {
                    VStack(spacing: 8) {
                        PictureView(picture: image, maxHeight: .infinity)
                        Text(ByteCountFormatter.string(fromByteCount: Int64(file.bytes), countStyle: .file))
                            .font(.caption).foregroundStyle(.secondary)
                    }
                    .padding()
                }
            } else if file.binary {
                ContentUnavailableView("Binary file", image: Glyph.binary.name,
                                       description: Text("\(file.bytes) bytes, so there's nothing to show."))
            } else {
                // A diff's file, with nothing changed: the same header, and
                // the same colours, text size and wrapping as the session's
                // diffs and a pull request's.
                VStack(spacing: 0) {
                    DiffFileHeader(path: path, shut: shut) {
                        shut.toggle()
                    } extras: {
                        EmptyView()
                    } actions: {
                        // The whole file, which is the only way to have what
                        // this shows a part of, or nothing of.
                        DownloadButton(path: path)
                        Button("Copy Path", systemImage: "doc.on.doc") { UIPasteboard.general.string = path }
                        Button("Copy Contents", systemImage: "doc.on.clipboard") { UIPasteboard.general.string = file.text }
                    }
                    if shut {
                        Spacer()
                    } else if let model {
                        DiffLines(model: model, jump: .constant(nil)).textSelection(.enabled)
                    }
                }
            }
        }
        .groveCanvas()
        .navigationTitle((path as NSString).lastPathComponent)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            DiffTitle(title: (path as NSString).lastPathComponent,
                      under: file.flatMap { f in
                          f.truncated ? "The first part of \(ByteCountFormatter.string(fromByteCount: Int64(f.bytes), countStyle: .file))" : nil
                      })
            ToolbarItem(placement: .primaryAction) {
                // A picture or a binary file has no lines to set: only the
                // download, which the header holds for text.
                if let file, file.image != nil || file.binary {
                    Menu {
                        DownloadButton(path: path)
                        Button("Copy Path", systemImage: "doc.on.doc") { UIPasteboard.general.string = path }
                    } label: {
                        Label("More", systemImage: "ellipsis.circle")
                    }
                } else {
                    Menu {
                        DiffStyleMenu()
                    } label: {
                        Label("View", systemImage: "gearshape")
                    }
                }
            }
        }
        .task {
            do {
                let read = try await server.api.file(name, path: path)
                if read.image == nil, !read.binary { model = DiffModel(file: read.text) }
                file = read
                // Coloured once highlight.js has it, as a diff's new side is.
                if !read.binary, read.image == nil {
                    model?.syntax = await DiffSyntax.of(original: "", modified: read.text, path: path)
                }
            } catch {
                self.error = error.userMessage
            }
        }
        .downloads(server: server, name: name)
    }
}
