import Foundation

// A pull request's files as folders, as the desktop's files tab draws them
// (`fileTree` in Pull.tsx): in the order the forge lists them, and a folder
// that holds nothing but one other folder folded into it, `apps/ios/Hura`,
// since three rows of indentation to reach a file is three rows of nothing.

/// A folder, or one of the files.
public struct PullFileNode: Identifiable, Equatable, Sendable {
    /// What the row says: one segment, or several joined with `/` where a
    /// folder held only one other.
    public var name: String
    /// The whole path, without Azure DevOps' leading `/`.
    public var path: String
    public var children: [PullFileNode]
    /// The file, for one; `nil` for a folder.
    public var file: PullFile?

    public var id: String { (file == nil ? "d:" : "f:") + path }
}

/// The files, folded into folders.
public func pullFileTree(_ files: [PullFile]) -> [PullFileNode] {
    var root = PullFileNode(name: "", path: "", children: [])
    for file in files {
        let bare = file.path.hasPrefix("/") ? String(file.path.dropFirst()) : file.path
        insert(file, parts: bare.split(separator: "/").map(String.init), at: 0, into: &root)
    }
    // Below the top: a prefix every file shares is still a row, where the
    // desktop's leaves it out, so the phone's narrower tree says where it is.
    return root.children.map(fold)
}

private func insert(_ file: PullFile, parts: [String], at i: Int, into node: inout PullFileNode) {
    let path = parts[...i].joined(separator: "/")
    if i == parts.count - 1 {
        node.children.append(PullFileNode(name: parts[i], path: path, children: [], file: file))
        return
    }
    if let d = node.children.firstIndex(where: { $0.file == nil && $0.name == parts[i] }) {
        insert(file, parts: parts, at: i + 1, into: &node.children[d])
    } else {
        var dir = PullFileNode(name: parts[i], path: path, children: [])
        insert(file, parts: parts, at: i + 1, into: &dir)
        node.children.append(dir)
    }
}

private func fold(_ n: PullFileNode) -> PullFileNode {
    var node = n
    while node.file == nil, node.children.count == 1, let only = node.children.first, only.file == nil {
        node = PullFileNode(name: "\(node.name)/\(only.name)", path: only.path, children: only.children)
    }
    node.children = node.children.map(fold)
    return node
}

/// One row of the tree as drawn: a node, and how deep it is.
public struct PullFileRow: Identifiable, Equatable, Sendable {
    public var node: PullFileNode
    public var depth: Int
    public var id: String { node.id }
}

/// The rows to draw, top to bottom, leaving out what is in a folder in
/// `closed` (by path).
public func pullFileRows(_ nodes: [PullFileNode], closed: Set<String>, depth: Int = 0) -> [PullFileRow] {
    nodes.flatMap { n -> [PullFileRow] in
        let row = PullFileRow(node: n, depth: depth)
        guard n.file == nil, !closed.contains(n.path) else { return [row] }
        return [row] + pullFileRows(n.children, closed: closed, depth: depth + 1)
    }
}
