import Foundation
import JavaScriptCore

/// Code coloured by highlight.js, run in JavaScriptCore: the phone's stand-in
/// for the Monaco tokenizers the desktop colours its files and diffs with.
///
/// What comes back is runs of text, each with the kind of token it is, line
/// by line, and no colours: the app picks those, so one answer is right in
/// light and in dark. highlight.js answers in HTML, which is read here by
/// hand rather than through `NSAttributedString`'s HTML import, which must
/// run on the main thread and takes a long file's worth of time doing it.
public actor Syntax {
    public static let shared = Syntax()

    /// What a run of text is, as far as its colour goes. `plain` is a run
    /// inside another that is not of its kind: the code in a template
    /// string's `${…}`.
    public enum Token: Sendable, Hashable {
        case plain, comment, keyword, string, number, regexp, type, tag, attribute, variable, meta
    }

    public struct Run: Sendable, Hashable {
        public var text: String
        /// `nil` where highlight.js said nothing about it.
        public var token: Token?

        public init(_ text: String, _ token: Token?) {
            self.text = text
            self.token = token
        }
    }

    /// Past this, a file is left plain: colouring it would take longer than
    /// it is worth on a phone.
    public static let limit = 512 * 1024

    private var hljs: JSValue?
    private var failed = false

    /// Its lines, each as its runs, in the language highlight.js knows by
    /// `language` (a name or an alias: `ts`, `py`, `rust`). `nil` for a
    /// language it does not know, or a text past `limit`. Line endings are
    /// taken as the diff takes them: `\r\n` is one.
    public func lines(_ text: String, language: String) -> [[Run]]? {
        guard text.utf8.count <= Self.limit, let hljs = load(),
              hljs.invokeMethod("getLanguage", withArguments: [language])?.isObject == true else { return nil }
        let source = text.replacingOccurrences(of: "\r\n", with: "\n")
        let options: [String: Any] = ["language": language, "ignoreIllegals": true]
        guard let html = hljs.invokeMethod("highlight", withArguments: [source, options])?
            .objectForKeyedSubscript("value"), html.isString, let value = html.toString() else { return nil }
        let lines = Self.lines(Self.runs(html: value))
        // Anything lost or gained on the way is a colouring of some other
        // text: better none.
        guard lines.map({ $0.map(\.text).joined() }).joined(separator: "\n") == source else { return nil }
        return lines
    }

    /// The language highlight.js knows a file by, from its name: its
    /// extension, which is an alias for most, or the name itself for the
    /// ones that have no extension. Unknown ones come back too, and
    /// `lines` says no to them.
    public nonisolated static func language(forPath path: String) -> String? {
        let name = (path as NSString).lastPathComponent
        switch name.lowercased() {
        case "dockerfile", "containerfile": return "dockerfile"
        case "makefile", "gnumakefile": return "makefile"
        case "cmakelists.txt": return "cmake"
        case "gemfile", "rakefile", "podfile", "fastfile": return "ruby"
        case "package.resolved", "flake.lock": return "json"
        default: break
        }
        let ext = (name as NSString).pathExtension.lowercased()
        if ext.isEmpty { return name.hasPrefix(".") && name.hasSuffix("rc") ? "bash" : nil }
        return also[ext] ?? ext
    }

    /// Extensions highlight.js has no alias for, by the language they are.
    private nonisolated static let also: [String: String] = [
        "mjs": "javascript", "cjs": "javascript", "mts": "typescript", "cts": "typescript",
        "jsonc": "json", "json5": "json", "jsonl": "json",
        "h": "c", "hh": "cpp", "hpp": "cpp", "cc": "cpp", "cxx": "cpp", "mm": "objectivec",
        "kts": "kotlin", "gradle": "groovy", "props": "xml", "csproj": "xml", "fsproj": "xml",
        "plist": "xml", "svg": "xml", "xaml": "xml", "storyboard": "xml", "resx": "xml",
        "zsh": "bash", "env": "bash", "tf": "ini", "lock": "ini", "conf": "ini", "cfg": "ini",
        "vue": "xml", "svelte": "xml", "astro": "xml", "mdx": "markdown", "txt": "plaintext",
    ]

    private func load() -> JSValue? {
        if let hljs { return hljs }
        guard !failed else { return nil }
        failed = true
        guard let url = Bundle.module.url(forResource: "highlight.min", withExtension: "js"),
              let script = try? String(contentsOf: url, encoding: .utf8),
              let context = JSContext() else { return nil }
        context.evaluateScript(script)
        guard let hljs = context.objectForKeyedSubscript("hljs"), hljs.isObject else { return nil }
        failed = false
        self.hljs = hljs
        return hljs
    }

    // MARK: Reading highlight.js's answer

    /// The runs in highlight.js's HTML, which holds nothing but text, five
    /// escapes, and `<span class="hljs-…">` around what it coloured, nested.
    static func runs(html: String) -> [Run] {
        var out: [Run] = []
        var stack: [Token?] = []
        /// How many of the open spans are a parameter list, where a name is
        /// plain, as Monaco has it, though highlight.js marks it `attr`.
        var params: [Bool] = []
        var text = ""
        func flush() {
            guard !text.isEmpty else { return }
            let token = stack.last(where: { $0 != nil }) ?? nil
            if let last = out.last, last.token == token {
                out[out.count - 1].text += text
            } else {
                out.append(Run(text, token))
            }
            text = ""
        }
        var i = html.startIndex
        while i < html.endIndex {
            let c = html[i]
            if c == "<" {
                guard let close = html[i...].firstIndex(of: ">") else { break }
                let tag = html[html.index(after: i)..<close]
                flush()
                if tag.hasPrefix("/") {
                    _ = stack.popLast()
                    _ = params.popLast()
                } else {
                    let classes = classes(of: tag)
                    let token = token(classes: classes)
                    stack.append(token == .attribute && params.contains(true) ? .plain : token)
                    params.append(classes.hasPrefix("hljs-params"))
                }
                i = html.index(after: close)
            } else if c == "&" {
                guard let end = html[i...].firstIndex(of: ";") else { text.append(c); i = html.index(after: i); continue }
                text += entity(html[html.index(after: i)..<end]) ?? String(html[i...end])
                i = html.index(after: end)
            } else {
                text.append(c)
                i = html.index(after: i)
            }
        }
        flush()
        return out
    }

    /// Runs cut at their line breaks, a list of them per line.
    static func lines(_ runs: [Run]) -> [[Run]] {
        var out: [[Run]] = [[]]
        for run in runs {
            let parts = run.text.split(separator: "\n", omittingEmptySubsequences: false)
            for (n, part) in parts.enumerated() {
                if n > 0 { out.append([]) }
                if !part.isEmpty { out[out.count - 1].append(Run(String(part), run.token)) }
            }
        }
        return out
    }

    private static func classes(of tag: Substring) -> Substring {
        guard let start = tag.range(of: "class=\"") else { return "" }
        let rest = tag[start.upperBound...]
        return rest[..<(rest.firstIndex(of: "\"") ?? rest.endIndex)]
    }

    private static func entity(_ name: Substring) -> String? {
        switch name {
        case "amp": "&"
        case "lt": "<"
        case "gt": ">"
        case "quot": "\""
        case "#x27", "#39", "apos": "'"
        default: nil
        }
    }

    /// A span's kind of token, from its classes: `hljs-keyword`, or a scope
    /// and what it is under it, `hljs-title class_`. Chosen to colour as
    /// Monaco's own themes do on the desktop, which leave a function's name
    /// and a property plain. `nil` takes the colour of what it is inside;
    /// `language-css`, around code in another language, is one.
    static func token(classes: Substring) -> Token? {
        let parts = classes.split(separator: " ")
        guard let first = parts.first, first.hasPrefix("hljs-") else { return nil }
        let under = Set(parts.dropFirst().map { $0.trimmingCharacters(in: CharacterSet(charactersIn: "_")) })
        switch first.dropFirst(5) {
        case "comment", "quote": return .comment
        case "keyword", "literal", "doctag", "section", "selector-tag": return .keyword
        case "string", "char": return .string
        case "number", "symbol", "bullet": return .number
        case "regexp", "link": return .regexp
        case "type": return .type
        case "title": return under.contains("class") || under.contains("inherited") ? .type : .plain
        case "name", "selector-class", "selector-id", "selector-attr", "selector-pseudo": return .tag
        case "attr", "attribute": return .attribute
        case "variable", "template-variable": return .variable
        case "meta": return under.contains("keyword") ? .keyword : under.contains("string") ? .string : .meta
        case "subst", "params", "property", "function", "built_in", "operator", "punctuation": return .plain
        default: return nil
        }
    }
}
