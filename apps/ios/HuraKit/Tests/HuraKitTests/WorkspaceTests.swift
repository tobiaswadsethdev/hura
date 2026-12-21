import Foundation
import Testing
@testable import HuraKit

/// Requests as hura-proto's `Request` reads them: tagged by `op`, the fields
/// beside the tag.
struct WorkspaceTests {
    private func json<T: Encodable>(_ value: T) throws -> [String: JSONValue] {
        let data = try JSONEncoder().encode(value)
        guard case let .object(o) = try JSONDecoder().decode(JSONValue.self, from: data) else {
            Issue.record("not an object")
            return [:]
        }
        return o
    }

    @Test func flattensTheFieldsBesideTheOp() throws {
        #expect(try json(Op(op: "destroy", body: Named(name: "fix-tests"))) == [
            "op": .string("destroy"), "name": .string("fix-tests"),
        ])
        #expect(try json(Op(op: "projects", body: Nothing())) == ["op": .string("projects")])
    }

    @Test func sendsANewSessionWithEveryField() throws {
        let s = NewSession(project: "hura", name: nil, repo: "git@github.com:me/hura.git", task: "fix the tests",
                           base: "main", policy: "standard", providers: ["github"], toolchains: ["rust"],
                           interface: "chat")
        #expect(try json(Op(op: "create", body: s)) == [
            "op": .string("create"),
            "project": .string("hura"),
            "name": .null,
            "repo": .string("git@github.com:me/hura.git"),
            "task": .string("fix the tests"),
            "base": .string("main"),
            "branch": .null,
            "policy": .string("standard"),
            "providers": .array([.string("github")]),
            "toolchains": .array([.string("rust")]),
            "start": .bool(true),
            "interface": .string("chat"),
            "ticket": .null,
            "pull": .null,
            "worktree": .bool(false),
            "model": .null,
            "files": .array([]),
        ])
    }

    /// A model and the task's files go as the server reads a chat message's:
    /// each file its name, type and base64, and nothing the phone keeps.
    @Test func sendsTheModelAndFilesASessionStartsWith() throws {
        let file = ChatUpload(name: "notes.txt", mime: "text/plain", bytes: Data("hi".utf8))
        let s = NewSession(project: nil, name: nil, repo: "r", task: "t", base: nil, policy: "standard",
                           providers: [], toolchains: [], interface: nil, model: "opus", files: [file])
        let sent = try json(Op(op: "create", body: s))
        #expect(sent["model"] == .string("opus"))
        #expect(sent["files"] == .array([.object([
            "name": .string("notes.txt"), "mime": .string("text/plain"), "data": .string("aGk="),
        ])]))
    }

    /// Codex is asked for by name; Claude Code by leaving the field out, so a
    /// server from before the choice gets the request it knows.
    @Test func sendsTheAgentOnlyForCodex() throws {
        let claude = NewSession(project: nil, name: nil, repo: "r", task: "t", base: nil, policy: "standard",
                                providers: [], toolchains: [], interface: nil)
        #expect(try json(claude)["agent"] == nil)
        var codex = claude
        codex.agent = "codex"
        #expect(try json(codex)["agent"] == .string("codex"))
    }

    /// The agents on offer and Codex's models; an older server says neither,
    /// and offers no choice.
    @Test func readsTheAgentsAndCodexsModels() throws {
        let raw = """
        {"policies":[],"toolchains":[],
         "providers":[{"name":"github","kind":"oauth"},
                      {"name":"claude:work","kind":"claude-code-oauth","default":true},
                      {"name":"codex:plus","kind":"codex-chatgpt","default":true},
                      {"name":"openai","kind":"openai-api-key"}],
         "providers_error":null,"default_policy":"standard","default_providers":[],"default_base":null,
         "skills":[],"mcp":[],"default_interface":"chat",
         "models":[{"model":"opus","label":"Opus","summary":""}],
         "agents":["claude","codex"],
         "codex_models":[{"model":"gpt-5.5","label":"GPT-5.5","summary":"Frontier"}]}
        """
        let o = try JSONDecoder().decode(NewOptions.self, from: Data(raw.utf8))
        #expect(o.agents == ["claude", "codex"])
        #expect(o.models(agent: "codex", account: "codex:plus").map(\.model) == ["gpt-5.5"])
        #expect(o.models(agent: "claude", account: "claude:work").map(\.model) == ["opus"])
        #expect(o.accounts(of: "codex").map(\.name) == ["codex:plus", "openai"])
        #expect(o.accounts(of: "claude").map(\.name) == ["claude:work"])
        // Each agent's default account, unless one of its own is ticked.
        #expect(o.withAccount(["github"], agent: "codex") == ["github", "codex:plus"])
        #expect(o.withAccount(["openai"], agent: "codex") == ["openai"])
        #expect(o.withAccount([], agent: "claude") == ["claude:work"])

        // A Codex account with a list of its own, said by a chat on it, is
        // offered that list; one without is offered the server's.
        let said = raw.replacingOccurrences(of: #""agents":"#, with: #""account_models":{"codex:plus":[{"model":"gpt-6.1-terra","label":"GPT-6.1 Terra","summary":""}]},"agents":"#)
        let o3 = try JSONDecoder().decode(NewOptions.self, from: Data(said.utf8))
        #expect(o3.models(agent: "codex", account: "codex:plus").map(\.model) == ["gpt-6.1-terra"])
        #expect(o3.models(agent: "codex", account: "openai").map(\.model) == ["gpt-5.5"])

        let old = """
        {"policies":[],"toolchains":[],"providers":[],"providers_error":null,"default_policy":"standard",
         "default_providers":[],"default_base":null,"skills":[],"mcp":[],"default_interface":"chat"}
        """
        let o2 = try JSONDecoder().decode(NewOptions.self, from: Data(old.utf8))
        #expect(o2.agents == nil)
        #expect(o2.models(agent: "codex", account: nil).isEmpty)
    }

    /// A session says where it runs; one from an older server says nothing
    /// and is a sandbox.
    @Test func readsWhereASessionRuns() throws {
        let json = #"{"name": "ios", "state": "ready", "backend": "worktree", "workdir": "/Users/me/wt/ios"}"#
        let worktree = try JSONDecoder().decode(Session.self, from: Data(json.utf8))
        #expect(worktree.isWorktree)
        #expect(worktree.workdir == "/Users/me/wt/ios")
        let old = try JSONDecoder().decode(Session.self, from: Data(#"{"name": "a", "state": "ready"}"#.utf8))
        #expect(!old.isWorktree)
    }

    @Test func sendsADecisionWhole() throws {
        let d = ChatDecision(allow: true, answers: ["Which order?": "Workspace first"])
        #expect(try json(d) == [
            "allow": .bool(true),
            "always": .bool(false),
            "message": .null,
            "answers": .object(["Which order?": .string("Workspace first")]),
            "mode": .null,
        ])
    }

    @Test func readsTheCreateFormsOptions() throws {
        let raw = """
        {"policies":[{"spec":"standard","summary":"the usual"}],
         "toolchains":[{"name":"rust","summary":"cargo"}],
         "providers":[{"name":"github","kind":"oauth"}],"providers_error":null,
         "default_policy":"standard","default_providers":["github"],"default_base":null,
         "skills":["review"],"mcp":[],"default_interface":"chat"}
        """
        let o = try JSONDecoder().decode(NewOptions.self, from: Data(raw.utf8))
        #expect(o.policies.first?.spec == "standard")
        #expect(o.defaultInterface == "chat")
        #expect(o.defaultBase == nil)
    }

    @Test func readsASessionsProjectAndAge() throws {
        let raw = """
        {"name":"fix-tests","sandbox":"hura-fix-tests","tmux":"agent","repo":"git@x:y.git","project":"hura",
         "base_branch":null,"work_branch":"tobias/fix-tests","task":"","ticket":null,"pull":null,"policy":null,
         "providers":[],"skills":[],"mcp":[],"toolchains":["rust"],"agent":"claude","interface":"chat",
         "created_at":1761840000,"state":"failed","failure":"clone refused"}
        """
        let s = try JSONDecoder().decode(Session.self, from: Data(raw.utf8))
        #expect(s.project == "hura")
        #expect(s.createdAt == 1_761_840_000)
        #expect(s.failure == "clone refused")
        #expect(s.toolchains == ["rust"])
    }

    @Test @MainActor func groupsWorktreesUnderTheirProjects() async {
        let server = Server(record: ServerRecord(serverID: "h_aaaabbbbccccdddd", name: "studio", host: "box", port: "1",
                                                 fingerprint: String(repeating: "ab", count: 32), token: "t"))
        server.load(projects: [Project(name: "hura", repo: "r", path: "/p")],
                    sessions: [Session(name: "old", state: "idle", project: "hura", createdAt: 1),
                               Session(name: "new", state: "idle", project: "hura", createdAt: 2),
                               Session(name: "stray", state: "idle", project: "gone", repo: "r"),
                               Session(name: "cli", state: "idle", repo: "r"),
                               Session(name: "chat", state: "idle")])
        #expect(server.worktrees(in: server.projects[0]).map(\.name) == ["new", "old"])
        #expect(Set(server.unfiled.map(\.name)) == ["stray", "cli"])
        // No repository is a chat, kept apart from the ones a project lost.
        #expect(server.chatOnly.map(\.name) == ["chat"])
    }

    /// Placed worktrees keep the order they were put in; one nobody has
    /// placed yet, like a worktree just started, comes above them.
    @Test @MainActor func worktreesAreDrawnInTheOrderTheyWerePut() async throws {
        let server = Server(record: ServerRecord(serverID: "h_aaaabbbbccccdddd", name: "studio", host: "box", port: "1",
                                                 fingerprint: String(repeating: "ab", count: 32), token: "t"))
        server.load(projects: [Project(name: "hura", repo: "r", path: "/p")],
                    sessions: [Session(name: "first", state: "idle", project: "hura", createdAt: 1, rank: 1),
                               Session(name: "second", state: "idle", project: "hura", createdAt: 2, rank: 0),
                               Session(name: "fresh", state: "idle", project: "hura", createdAt: 3)])
        #expect(server.worktrees(in: server.projects[0]).map(\.name) == ["fresh", "second", "first"])
        let decoded = try JSONDecoder().decode(Session.self, from: Data(#"{"name":"a","state":"idle","rank":4}"#.utf8))
        #expect(decoded.rank == 4)
    }

    @Test @MainActor func aDeleteHidesTheSessionAtOnceAndBringsItBackIfItFails() async throws {
        // Nothing listens on 127.0.0.1:1, so the delete itself fails.
        let server = Server(record: ServerRecord(serverID: "h_aaaabbbbccccdddd", name: "studio", host: "127.0.0.1", port: "1",
                                                 fingerprint: String(repeating: "ab", count: 32), token: "t"))
        server.load(projects: [], sessions: [Session(name: "doomed", state: "idle"), Session(name: "kept", state: "idle")])
        server.destroy("doomed")
        #expect(server.sessions.map(\.name) == ["kept"])
        for _ in 0..<100 where server.deleteFailure == nil { try await Task.sleep(for: .milliseconds(50)) }
        #expect(server.deleteFailure?.hasPrefix("doomed wasn't deleted") == true)
        #expect(server.sessions.map(\.name) == ["doomed", "kept"])
    }
}

struct ProjectDefaultsTests {
    @Test func readsAProjectsDefaultsAndLeavesOutWhatIsUnset() throws {
        let raw = #"{"name":"hura","repo":"r","path":"/p","created_at":1,"defaults":{"interface":"chat","base":"main"}}"#
        let p = try JSONDecoder().decode(Project.self, from: Data(raw.utf8))
        #expect(p.defaults == ProjectDefaults(interface: "chat", base: "main"))
        let old = try JSONDecoder().decode(Project.self, from: Data(#"{"name":"a","repo":"r","path":"/p","created_at":1}"#.utf8))
        #expect(old.defaults.isEmpty)
        let sent = try JSONDecoder().decode(JSONValue.self, from: JSONEncoder().encode(ProjectDefaults(worktree: true)))
        #expect(sent == .object(["worktree": .bool(true)]))
    }
}
