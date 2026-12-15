import Testing
@testable import HuraKit

/// A pull request's files as the phone draws them: folders, folded where one
/// holds only another, in the forge's order.
struct PullFileTreeTests {
    private func file(_ path: String) -> PullFile {
        PullFile(path: path, oldPath: nil, change: "modified", additions: 1, deletions: 0)
    }

    /// Each row as `depth name`, files marked with a trailing `*`.
    private func drawn(_ rows: [PullFileRow]) -> [String] {
        rows.map { "\($0.depth) \($0.node.name)\($0.node.file == nil ? "" : "*")" }
    }

    @Test func foldsFoldersThatHoldOnlyAnother() {
        let tree = pullFileTree([
            file("apps/ios/Hura/Trackers/PullView.swift"),
            file("apps/ios/Hura/Trackers/TicketView.swift"),
            file("apps/ios/Hura/HuraApp.swift"),
            file("docs/tickets.md"),
            file("README.md"),
        ])
        #expect(drawn(pullFileRows(tree, closed: [])) == [
            "0 apps/ios/Hura",
            "1 Trackers",
            "2 PullView.swift*",
            "2 TicketView.swift*",
            "1 HuraApp.swift*",
            "0 docs",
            "1 tickets.md*",
            "0 README.md*",
        ])
        #expect(tree[0].path == "apps/ios/Hura")
        #expect(tree[0].children[0].path == "apps/ios/Hura/Trackers")
    }

    @Test func aSharedPrefixIsStillARow() {
        let tree = pullFileTree([file("/src/a.rs"), file("/src/b.rs")])
        #expect(drawn(pullFileRows(tree, closed: [])) == ["0 src", "1 a.rs*", "1 b.rs*"])
        #expect(tree[0].children[0].file?.path == "/src/a.rs", "the forge's own path, for its diff")
    }

    @Test func aClosedFolderHidesWhatIsInIt() {
        let tree = pullFileTree([file("a/b/c.txt"), file("a/d.txt"), file("e.txt")])
        #expect(drawn(pullFileRows(tree, closed: ["a/b"])) == ["0 a", "1 b", "1 d.txt*", "0 e.txt*"])
        #expect(drawn(pullFileRows(tree, closed: ["a"])) == ["0 a", "0 e.txt*"])
    }
}
