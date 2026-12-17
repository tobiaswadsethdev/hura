import Foundation
import Testing
@testable import HuraKit

/// highlight.js's answer, read back as runs of text by line.
struct SyntaxTests {
    private func tokens(_ line: [Syntax.Run]) -> [String: Syntax.Token?] {
        Dictionary(line.map { ($0.text.trimmingCharacters(in: .whitespaces), $0.token) }, uniquingKeysWith: { a, _ in a })
    }

    @Test func colouredByLineWithTheTextKeptWhole() async throws {
        let source = "// a & b < c\nconst s = \"x\" + 1;\n/* one\n   two */\nclass A {}"
        let lines = try #require(await Syntax.shared.lines(source, language: "ts"))
        #expect(lines.count == 5)
        #expect(lines.map { $0.map(\.text).joined() } == source.components(separatedBy: "\n"))
        #expect(lines[0] == [Syntax.Run("// a & b < c", .comment)])
        let second = tokens(lines[1])
        #expect(second["const"] == .keyword)
        #expect(second["\"x\""] == .string)
        #expect(second["1"] == .number)
        // A comment across lines is a comment on both.
        #expect(lines[2].allSatisfy { $0.token == .comment })
        #expect(lines[3].allSatisfy { $0.token == .comment })
        #expect(tokens(lines[4])["A"] == .type)
    }

    @Test func windowsLineEndingsAreOneBreak() async throws {
        let lines = try #require(await Syntax.shared.lines("a = 1\r\nb = 2\r\n", language: "python"))
        #expect(lines.map { $0.map(\.text).joined() } == ["a = 1", "b = 2", ""])
    }

    @Test func anUnknownLanguageIsLeftPlain() async {
        #expect(await Syntax.shared.lines("x", language: "no-such-language") == nil)
        #expect(await Syntax.shared.lines(String(repeating: "x", count: Syntax.limit + 1), language: "ts") == nil)
    }

    @Test func templateCodeIsPlainInsideAString() {
        let runs = Syntax.runs(html: #"<span class="hljs-string">`a <span class="hljs-subst">${b}</span>`</span>"#)
        #expect(runs == [Syntax.Run("`a ", .string), Syntax.Run("${b}", .plain), Syntax.Run("`", .string)])
    }

    @Test func aParameterIsPlainThoughHighlightJSCallsItAnAttribute() async throws {
        let lines = try #require(await Syntax.shared.lines("const f = (total: number) => 1;\nconst o = { a: 1 };", language: "ts"))
        #expect(tokens(lines[0])["total"] ?? nil != .attribute)
        #expect(tokens(lines[1])["a"] == .attribute)
    }

    @Test func languagesByFileName() {
        #expect(Syntax.language(forPath: "src/app.tsx") == "tsx")
        #expect(Syntax.language(forPath: "lib/x.mjs") == "javascript")
        #expect(Syntax.language(forPath: "deploy/Dockerfile") == "dockerfile")
        #expect(Syntax.language(forPath: "include/a.h") == "c")
        #expect(Syntax.language(forPath: "LICENSE") == nil)
    }

    @Test func theExtensionsAFileIsNamedByAreLanguagesItKnows() async {
        for path in ["a.ts", "a.tsx", "a.jsx", "a.py", "a.rs", "a.go", "a.swift", "a.kt", "a.cs", "a.rb", "a.yml",
                     "a.toml", "a.md", "a.sh", "a.json", "a.html", "a.css", "a.scss", "a.sql", "a.java", "a.php",
                     "a.vue", "a.h", "Dockerfile", "Makefile"] {
            let language = Syntax.language(forPath: path) ?? ""
            #expect(await Syntax.shared.lines("x", language: language) != nil, "\(path) as \(language)")
        }
    }
}
