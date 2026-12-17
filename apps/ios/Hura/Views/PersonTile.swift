import HuraKit
import SwiftUI
import UIKit

extension EnvironmentValues {
    /// The tracker the people on a screen are from, whose pictures are read
    /// through it. Without one, everybody is their monogram.
    @Entry var peopleTracker: StoredTracker?
}

/// Somebody, as their tracker's picture of them in the tile a monogram has:
/// their monogram where there is no picture, until it has been read, and
/// when it could not be.
///
/// A picture is read as a pull request's images are, by hura cloud through
/// the tracker; the phone loads nothing from the address itself.
struct PersonTile: View {
    let name: String
    var avatar: String?
    var size: CGFloat = 20
    @Environment(\.peopleTracker) private var tracker
    @State private var image: UIImage?

    var body: some View {
        Group {
            if let image {
                Image(uiImage: image)
                    .resizable()
                    .scaledToFill()
                    .frame(width: size, height: size)
                    .clipShape(RoundedRectangle(cornerRadius: size / 4, style: .continuous))
                    .accessibilityHidden(true)
            } else {
                ProjectMonogram(name: name, size: size)
            }
        }
        // By the picture, not its address, which GHE.com signs afresh on
        // every read of the screen.
        .task(id: avatar.map(TrackerCore.avatarKey)) { await load() }
    }

    private func load() async {
        guard let tracker, let avatar else { return }
        if let read = await PersonPictures.image(tracker, url: avatar) { image = read }
    }
}

/// People's pictures, once per launch: the same few faces are on every
/// comment, and a screen is read again on every refresh. Each is asked for
/// once however many tiles want it at the same moment, and one that could not
/// be read is asked for again after a while rather than on every refresh.
@MainActor enum PersonPictures {
    private static var read: [String: UIImage] = [:]
    private static var asking: [String: Task<Picture?, Never>] = [:]

    static func image(_ tracker: StoredTracker, url: String) async -> UIImage? {
        let key = "\(tracker.source.name)\u{0}\(TrackerCore.avatarKey(url))"
        if let had = read[key] { return had }
        let reading: Task<Picture?, Never>
        if let already = asking[key] {
            reading = already
        } else {
            reading = Task { try? await TrackerCore.avatar(tracker, url: url) }
            asking[key] = reading
        }
        guard let picture = await reading.value,
              let data = Data(base64Encoded: picture.data),
              let image = UIImage(data: data)
        else {
            Task {
                try? await Task.sleep(for: .seconds(600))
                if asking[key] == reading { asking[key] = nil }
            }
            return nil
        }
        read[key] = image
        asking[key] = nil
        return image
    }
}
