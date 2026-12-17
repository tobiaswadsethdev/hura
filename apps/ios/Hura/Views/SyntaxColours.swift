import HuraKit
import SwiftUI
import UIKit

/// Code's colours: Monaco's own light and dark themes (`vs`, `vs-dark`),
/// which the desktop's files and diffs are drawn in, so a line reads the same
/// on both. Each follows the screen into light or dark by itself, so nothing
/// is coloured again when it changes.
extension Syntax.Token {
    var colour: Color? {
        switch self {
        case .plain: nil
        case .comment: .code(light: 0x008000, dark: 0x6A9955)
        case .keyword: .code(light: 0x0000FF, dark: 0x569CD6)
        case .string: .code(light: 0xA31515, dark: 0xCE9178)
        case .number: .code(light: 0x098658, dark: 0xB5CEA8)
        case .regexp: .code(light: 0x811F3F, dark: 0xD16969)
        case .type: .code(light: 0x267F99, dark: 0x4EC9B0)
        case .tag: .code(light: 0x800000, dark: 0x569CD6)
        case .attribute: .code(light: 0x0451A5, dark: 0x9CDCFE)
        case .variable: .code(light: 0x001188, dark: 0x9CDCFE)
        case .meta: .code(light: 0x808080, dark: 0x9B9B9B)
        }
    }
}

private extension Color {
    static func code(light: UInt32, dark: UInt32) -> Color {
        func rgb(_ hex: UInt32) -> UIColor {
            UIColor(red: CGFloat(hex >> 16 & 0xFF) / 255, green: CGFloat(hex >> 8 & 0xFF) / 255,
                    blue: CGFloat(hex & 0xFF) / 255, alpha: 1)
        }
        return Color(UIColor { $0.userInterfaceStyle == .dark ? rgb(dark) : rgb(light) })
    }
}

extension AttributedString {
    /// A line's runs, coloured; tabs as `shown` draws them, when asked.
    init(_ runs: [Syntax.Run], tabs: ((String) -> String)? = nil) {
        self.init()
        for run in runs {
            var piece = AttributedString(tabs?(run.text) ?? run.text)
            if let colour = run.token?.colour { piece.foregroundColor = colour }
            append(piece)
        }
    }
}

/// Both sides of a diff coloured, line by line, as each whole file is: a
/// comment or a string that runs over lines is one on every line of it.
struct DiffSyntax {
    let old: [[Syntax.Run]]?
    let new: [[Syntax.Run]]?

    /// A line's runs, from the side it is numbered on, when they are its
    /// text: the new side's for a line on both.
    func runs(_ line: UnifiedDiff.Line) -> [Syntax.Run]? {
        let runs: [Syntax.Run]? = if let n = line.new { new.flatMap { n <= $0.count ? $0[n - 1] : nil } }
            else if let o = line.old { old.flatMap { o <= $0.count ? $0[o - 1] : nil } }
            else { nil }
        guard let runs, runs.map(\.text).joined() == line.text else { return nil }
        return runs
    }

    /// Each file's, once coloured: a pull request's files are drawn again as
    /// they are scrolled back to.
    @MainActor private static var cache: [Int: DiffSyntax] = [:]

    /// `nil` where the file's language is not one highlight.js has.
    @MainActor
    static func of(original: String, modified: String, path: String) async -> DiffSyntax? {
        guard let language = Syntax.language(forPath: path) else { return nil }
        var key = Hasher()
        key.combine(language)
        key.combine(original)
        key.combine(modified)
        let id = key.finalize()
        if let known = cache[id] { return known }
        let old = original.isEmpty ? [] : await Syntax.shared.lines(original, language: language)
        let new = modified.isEmpty ? [] : await Syntax.shared.lines(modified, language: language)
        guard old != nil || new != nil else { return nil }
        let made = DiffSyntax(old: old, new: new)
        if cache.count > 64 { cache.removeAll() }
        cache[id] = made
        return made
    }
}
