import Foundation
import Network
import Testing
@testable import HuraKit

struct PlainTests {
    @Test func aRefusedConnectionSaysWhatToCheck() {
        let said = Plain.network(.posix(.ECONNREFUSED))
        #expect(said.contains("hurad running"))
        #expect(!said.contains("POSIX"))
    }

    @Test func theServersClausesStartLikeSentences() {
        #expect(ServerError.failed(kind: "failed", message: "no session named `x`").errorDescription == "No session named `x`")
        #expect(Plain.sentence("hura cloud is busy") == "hura cloud is busy")
        #expect(Plain.sentence("`sbx` is missing") == "`sbx` is missing")
    }

    @Test func aDecoderNeverSpeaksForItself() throws {
        do {
            _ = try JSONDecoder().decode(Int.self, from: Data("\"x\"".utf8))
            Issue.record("decoded")
        } catch {
            #expect(error.userMessage == "The answer couldn't be read. hura may need updating.")
        }
    }

    @Test func aServerErrorStatusIsNotJustANumber() {
        #expect(ServerError.http(502).errorDescription == "The server ran into a problem answering (HTTP 502).")
    }

    @Test func theServersKnownFailuresAreSaidPlainly() {
        #expect(Plain.server("could not reach the server at 127.0.0.1:7433: Connection refused (os error 61)")
            == "Can't connect to the server. Is hurad running?")
        #expect(Plain.server("could not reach the forward: Connection refused (os error 111)")
            == "Can't reach the agent in its sandbox.")
        #expect(Plain.server("no session named `x`") == "No session named `x`")
    }

    @Test func aLongFailureIsCutToWhatWasBeingDone() {
        let long = "could not create the session: sbx create failed: exit status 1: " + String(repeating: "x", count: 200)
        #expect(Plain.server(long) == "Could not create the session.")
    }
}
