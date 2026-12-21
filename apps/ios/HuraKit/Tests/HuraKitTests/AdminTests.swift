import Foundation
import Testing
@testable import HuraKit

struct AdminTests {
    @Test func writesEverySettingEvenWhenItIsTheDefault() throws {
        let data = try JSONEncoder().encode(Op(op: "set-settings", body: ServerSettings(branchPrefix: "tobias", providers: [])))
        let v = try JSONDecoder().decode(JSONValue.self, from: data)
        #expect(v == .object([
            "op": .string("set-settings"), "branch_prefix": .string("tobias"), "base": .null, "policy": .null,
            "providers": .array([]), "auto_update": .null, "interface": .null, "names": .null, "queue_limit": .null,
        ]))
    }

    @Test func forgetsASecretWithANullValue() throws {
        struct Body: Encodable {
            var name: String
            var value: String?
            func encode(to encoder: Encoder) throws {
                var c = encoder.container(keyedBy: CodingKeys.self)
                try c.encode(name, forKey: .name)
                try c.encode(value, forKey: .value)
            }
            enum CodingKeys: String, CodingKey { case name, value }
        }
        let v = try JSONDecoder().decode(JSONValue.self, from: JSONEncoder().encode(Body(name: "T", value: nil)))
        #expect(v["value"] == .null)
    }

    @Test func readsIntegrations() throws {
        let raw = """
        {"mcp":[{"name":"jira","url":"http://h:1/mcp","managed":true,"image":"img","state":"crashing","container":"c",
          "secrets":[{"name":"JIRA_TOKEN","set":false,"used_by":["jira"]}],"problem":"JIRA_TOKEN is not set","log":"boom"}],
         "secrets":[{"name":"JIRA_TOKEN","set":false,"used_by":["jira"]}],
         "skills":[{"name":"ship-pr","origin":"/x","uploaded_at":5}],"configured_skills":["review"]}
        """
        let i = try JSONDecoder().decode(Integrations.self, from: Data(raw.utf8))
        #expect(i.mcp.first?.secrets.first?.usedBy == ["jira"])
        #expect(i.skills.first?.uploadedAt == 5)
        #expect(i.configuredSkills == ["review"])
    }

    @Test func readsSettings() throws {
        let raw = #"{"path":"/c.toml","present":false,"settings":{"branch_prefix":null,"base":null,"policy":"open","providers":null,"auto_update":false,"interface":"chat"},"default_branch_prefix":"hura"}"#
        let s = try JSONDecoder().decode(SettingsView.self, from: Data(raw.utf8))
        #expect(s.settings.autoUpdate == false && s.settings.policy == "open" && s.defaultBranchPrefix == "hura")
    }

    /// A server lists an agent's accounts and the sign-in waiting on a code;
    /// an older one says nothing, and has no accounts.
    @Test func readsTheAgentAccounts() throws {
        let raw = #"{"path":"/c.toml","present":true,"settings":{"branch_prefix":null,"base":null,"policy":null,"providers":null,"auto_update":null,"interface":null},"default_branch_prefix":"hura","agents":[{"agent":"claude","accounts":[{"label":"personal","name":"claude:personal","default":false},{"label":"work","name":"claude:work","default":true}],"pending":{"label":"client","link":"https://claude.com/cai/oauth/authorize?code=true"},"can_sign_in":true}]}"#
        let s = try JSONDecoder().decode(SettingsView.self, from: Data(raw.utf8))
        let claude = try #require(s.agents.first)
        #expect(claude.accounts.map(\.name) == ["claude:personal", "claude:work"])
        #expect(claude.accounts.filter(\.isDefault).map(\.label) == ["work"])
        #expect(claude.pending?.label == "client" && claude.canSignIn)
        let old = #"{"path":"/c.toml","present":false,"settings":{"branch_prefix":null,"base":null,"policy":null,"providers":null,"auto_update":null,"interface":null},"default_branch_prefix":"hura"}"#
        #expect(try JSONDecoder().decode(SettingsView.self, from: Data(old.utf8)).agents.isEmpty)
    }

    /// Codex's sign-in is a device code: the code to type on the link's page
    /// comes with the link, where Claude's has none.
    @Test func readsCodexsDeviceCode() throws {
        let raw = #"{"path":"/c.toml","present":true,"settings":{"branch_prefix":null,"base":null,"policy":null,"providers":null,"auto_update":null,"interface":null},"default_branch_prefix":"hura","agents":[{"agent":"claude","accounts":[],"pending":{"label":"work","link":"https://claude.com/cai/oauth/authorize","code":null},"can_sign_in":true},{"agent":"codex","accounts":[{"label":"plus","name":"codex:plus","default":true}],"pending":{"label":"team","link":"https://auth.openai.com/codex/device","code":"EZGF-G4UG3"},"can_sign_in":true}]}"#
        let s = try JSONDecoder().decode(SettingsView.self, from: Data(raw.utf8))
        #expect(s.agents.map(\.agent) == ["claude", "codex"])
        #expect(s.agents[0].pending?.code == nil)
        let codex = s.agents[1]
        #expect(codex.accounts.map(\.name) == ["codex:plus"])
        #expect(codex.pending?.label == "team" && codex.pending?.code == "EZGF-G4UG3")
        #expect(codex.pending?.link == "https://auth.openai.com/codex/device")
    }

    /// The steps are tagged by `do`, as the server's enum is.
    @Test func writesTheSignInSteps() throws {
        func json(_ op: AgentAuthOp) throws -> [String: String] {
            try JSONDecoder().decode([String: String].self, from: JSONEncoder().encode(op))
        }
        #expect(try json(.begin(label: "work")) == ["do": "begin", "label": "work"])
        #expect(try json(.finish(code: "abc#def")) == ["do": "finish", "code": "abc#def"])
        #expect(try json(.cancel) == ["do": "cancel"])
        #expect(try json(.token(label: "work", token: "sk-ant-oat01-x")) == ["do": "token", "label": "work", "token": "sk-ant-oat01-x"])
        #expect(try json(.signOut(label: "work")) == ["do": "sign-out", "label": "work"])
        #expect(try json(.makeDefault(label: "work")) == ["do": "make-default", "label": "work"])
    }
}
