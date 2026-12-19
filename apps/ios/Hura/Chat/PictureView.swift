import HuraKit
import SwiftUI
import UIKit

/// Reads a sandbox path as an image, for the worktree a chat is about:
/// relative to the working copy, or absolute. Unset where there is none, and
/// then a reply's image is its alt text.
struct ReadPictureKey: EnvironmentKey {
    static let defaultValue: (@MainActor (String) async -> Picture?)? = nil
}

extension EnvironmentValues {
    var readPicture: (@MainActor (String) async -> Picture?)? {
        get { self[ReadPictureKey.self] }
        set { self[ReadPictureKey.self] = newValue }
    }

    /// Reads an https image a pull request's text names, through its tracker.
    /// Unset everywhere else: an image at a URL is its alt text.
    @Entry var readForgePicture: (@MainActor (String) async -> Picture?)?

    /// Fetches a picture a conversation's replay held back, from its host.
    /// Unset where there is none to ask, as in a conversation read back from
    /// this phone's history, and there such a picture is not drawn.
    @Entry var heldPicture: (@MainActor (HeldPicture) async -> Picture?)?

    /// Opens a picture full screen from a view that stays put while the
    /// rows under it are drawn again (`picturesOpenHere`). Unset, a picture
    /// opens from its own row.
    @Entry var openPicture: (@MainActor (UIImage) -> Void)?
}

/// A picture opened full screen, by a view that outlives the row it was in.
private struct OpenedPicture: Identifiable {
    let id = UUID()
    let image: UIImage
}

private struct PicturesOpenHere: ViewModifier {
    @State private var opened: OpenedPicture?

    func body(content: Content) -> some View {
        content
            .environment(\.openPicture) { opened = OpenedPicture(image: $0) }
            .fullScreenCover(item: $opened) { PictureScreen(image: $0.image) }
    }
}

extension View {
    /// Pictures inside open from here rather than from their rows. A row's
    /// cover went when the row did, and a conversation's rows are drawn
    /// again, and may be made anew, with every update while a turn runs: an
    /// opened picture closed under you as the agent went on.
    func picturesOpenHere() -> some View {
        modifier(PicturesOpenHere())
    }
}

/// An image, fitted to the width it is given and no taller than `maxHeight`.
/// A tap opens it on its own, to zoom.
struct PictureView: View {
    let picture: Picture
    var maxHeight: CGFloat = 360
    @Environment(\.heldPicture) private var fetchHeld
    @Environment(\.openPicture) private var openPicture
    @State private var image: UIImage?
    @State private var opened = false

    var body: some View {
        Group {
            if let image {
                Image(uiImage: image)
                    .resizable()
                    .scaledToFit()
                    .frame(maxHeight: min(maxHeight, image.size.height))
                    .clipShape(RoundedRectangle(cornerRadius: 8))
                    .onTapGesture {
                        if let openPicture { openPicture(image) } else { opened = true }
                    }
                    .accessibilityAddTraits(.isButton)
                    .fullScreenCover(isPresented: $opened) { PictureScreen(image: image) }
            } else {
                Label("Image", systemImage: "photo").font(.caption).foregroundStyle(.secondary)
            }
        }
        .task(id: picture) {
            if let held = picture.held, picture.data.isEmpty {
                guard let fetched = await fetchHeld?(held) else { return }
                image = await Self.decode(fetched)
            } else {
                image = await Self.decode(picture)
            }
        }
    }

    /// Off the main actor: a screenshot is megabytes of base64.
    nonisolated static func decode(_ picture: Picture) async -> UIImage? {
        await Task.detached(priority: .userInitiated) { picture.bytes.flatMap(UIImage.init(data:)) }.value
    }
}

/// One image, full screen, pinched to zoom and dragged when zoomed.
struct PictureScreen: View {
    let image: UIImage
    @Environment(\.dismiss) private var dismiss
    @State private var scale: CGFloat = 1
    @State private var settled: CGFloat = 1
    @State private var offset: CGSize = .zero
    @State private var dragged: CGSize = .zero

    var body: some View {
        Image(uiImage: image)
            .resizable()
            .scaledToFit()
            .scaleEffect(scale)
            .offset(offset)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Color.black.ignoresSafeArea())
            .gesture(MagnifyGesture()
                .onChanged { scale = max(1, settled * $0.magnification) }
                .onEnded { _ in
                    settled = scale
                    if scale == 1 { withAnimation { offset = .zero; dragged = .zero } }
                })
            .simultaneousGesture(DragGesture()
                .onChanged { v in
                    guard scale > 1 else { return }
                    offset = CGSize(width: dragged.width + v.translation.width,
                                    height: dragged.height + v.translation.height)
                }
                .onEnded { _ in dragged = offset })
            .onTapGesture(count: 2) {
                withAnimation {
                    scale = scale > 1 ? 1 : 2.5
                    settled = scale
                    if scale == 1 { offset = .zero; dragged = .zero }
                }
            }
            // Its own buttons rather than a navigation bar's, which squeezed
            // "Done" down to "D…".
            .overlay(alignment: .top) {
                HStack {
                    Button("Done") { dismiss() }
                        .font(.body.weight(.semibold))
                        .fixedSize()
                        .padding(.horizontal, 16)
                        .frame(height: 44)
                        .contentShape(Capsule())
                        .glass(interactive: true)
                    Spacer()
                    ShareLink(item: Image(uiImage: image), preview: SharePreview("Image", image: Image(uiImage: image))) {
                        Image(systemName: "square.and.arrow.up")
                            .font(.body.weight(.semibold))
                            .frame(width: 44, height: 44)
                            .contentShape(Circle())
                            .glass(in: Circle(), interactive: true)
                    }
                }
                .buttonStyle(.plain)
                .foregroundStyle(.white)
                .padding(.horizontal, 16)
                .padding(.top, 8)
            }
            .environment(\.colorScheme, .dark)
    }
}

/// An image a reply names: read from the sandbox when it is a file there, its
/// alt text otherwise.
struct MarkdownPicture: View {
    let alt: String
    let src: String
    @Environment(\.readPicture) private var read
    @Environment(\.readForgePicture) private var readForge
    @State private var picture: Picture?
    @State private var tried = false

    var body: some View {
        if let picture {
            PictureView(picture: picture)
        } else {
            Text(alt.isEmpty ? src : "[\(alt)]")
                .foregroundStyle(.secondary)
                .task(id: src) {
                    guard !tried else { return }
                    if let read, let path = Picture.sandboxPath(src) {
                        tried = true
                        picture = await read(path)
                    } else if let readForge, src.hasPrefix("https://") {
                        tried = true
                        picture = await readForge(src)
                    }
                }
        }
    }
}
