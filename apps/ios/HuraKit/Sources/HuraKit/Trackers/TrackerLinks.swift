import Foundation

// A link to a ticket or a pull request, as the tracker that can read it:
// hura-core's `tracker::link`, in Swift, so a tap on a link needs nothing from
// hura cloud to know whether it stays in the app. Both are held to the same
// cases, `crates/hura-core/src/tracker/link-cases.json`.
//
// Only what the app reads in full is matched: a Jira ticket, a Fizzy card, and
// a pull request on GitHub or Azure DevOps. Whether the tracker can actually
// read it is found out by asking; one it cannot goes on to the browser.

/// What a link opens in the app (`tracker::link::Target`).
public enum TrackerLink: Equatable, Hashable, Sendable {
    /// A ticket, by the key `issue` reads it with: `WEB-12`, or a Fizzy card
    /// as `{account}#{number}`, the account by the number in its address.
    case ticket(tracker: String, kind: String, key: String)
    /// A pull request, as `pull` reads it: `owner/name` on GitHub, the
    /// repository's name on Azure DevOps.
    case pull(tracker: String, kind: String, repo: String, id: String)

    /// Which of `trackers` reads what `url` links to, and as what. `nil` for
    /// any other link, which is the browser's.
    public static func resolve(_ url: String, trackers: [TrackerSource]) -> TrackerLink? {
        let url = url.trimmingCharacters(in: .whitespacesAndNewlines)
        let lower = url.lowercased()
        guard lower.hasPrefix("https://") || lower.hasPrefix("http://"), let host = hostOf(url) else { return nil }
        return github(url, trackers) ?? azure(url, trackers) ?? ticket(url, host, trackers)
    }

    /// A pull request on github.com or a server one of the GitHub trackers is on.
    private static func github(_ url: String, _ trackers: [TrackerSource]) -> TrackerLink? {
        guard let link = githubLink(url) else { return nil }
        let onHost = trackers.filter { $0.kind == "git-hub" && hostOf(githubWeb($0)) == link.host }
        let full = "\(link.owner)/\(link.repo)"
        // The one that names its repository, since that is the token meant
        // for it; otherwise the first on the host.
        guard let t = onHost.first(where: { $0.repo?.lowercased() == full.lowercased() }) ?? onHost.first else {
            return nil
        }
        return .pull(tracker: t.name, kind: "git-hub", repo: full, id: link.number)
    }

    /// A pull request in an organisation one of the Azure DevOps trackers reads.
    private static func azure(_ url: String, _ trackers: [TrackerSource]) -> TrackerLink? {
        guard let link = azureLink(url) else { return nil }
        let inOrg = trackers.filter { $0.kind == "azure-dev-ops" && $0.org?.lowercased() == link.org.lowercased() }
        // A tracker reads one project's pull requests: the one for the
        // link's, or else one in its organisation, whose answer says.
        guard let t = inOrg.first(where: { $0.project?.lowercased() == link.project.lowercased() }) ?? inOrg.first else {
            return nil
        }
        return .pull(tracker: t.name, kind: "azure-dev-ops", repo: link.repo, id: link.id)
    }

    /// A Jira ticket or a Fizzy card, on the site one of those trackers is on.
    private static func ticket(_ url: String, _ host: String, _ trackers: [TrackerSource]) -> TrackerLink? {
        let path = segments(url)
        for t in trackers {
            switch t.kind {
            case "jira" where hostOf(t.site ?? "") == host:
                if let key = jiraKey(url, path) { return .ticket(tracker: t.name, kind: "jira", key: key) }
            case "fizzy" where hostOf(fizzySite(t)) == host:
                if path.count >= 3, path[1] == "cards", isNumber(path[0]), isNumber(path[2]) {
                    return .ticket(tracker: t.name, kind: "fizzy", key: "\(path[0])#\(path[2])")
                }
            default:
                break
            }
        }
        return nil
    }
}

// MARK: Opening one

extension TrackerLink {
    /// A ticket a link opened, as the inbox's row for it would be: read in
    /// full, so one the tracker cannot read is an error, and the link goes to
    /// the browser instead.
    static func task(of issue: TrackerIssue, id: String) -> TrackerTask {
        let mine = { (p: IssuePerson?) in p?.me == true }
        return TrackerTask(
            tracker: issue.tracker, kind: issue.kind, id: id, key: issue.key, title: issue.title, url: issue.url,
            status: issue.status, itemType: issue.itemType,
            // Named for a server's prefix when work starts, as every row is.
            sessionName: "", branch: "", repo: nil,
            relation: mine(issue.assignee) ? "assigned" : mine(issue.reporter) ? "created" : "matched",
            filters: [], updated: issue.updated, comments: issue.commentsTotal, lastCommenter: nil,
            lastCommentMine: false,
            // Only Jira's is read, and there the key is the id.
            parent: issue.kind == "jira" ? issue.parent?.key : nil)
    }

    /// A pull request a link opened, as the inbox's row for it would be.
    static func summary(of d: PullDetail) -> PullRequestSummary {
        let at = d.kind == "azure-dev-ops" ? "/pullrequest/" : "/pull/"
        let repoURL = d.url.range(of: at, options: .backwards).map { String(d.url[..<$0.lowerBound]) } ?? ""
        return PullRequestSummary(
            tracker: d.tracker, kind: d.kind, id: d.id, key: d.key, title: d.title, url: d.url, repo: d.repo,
            repoURL: repoURL, relation: d.mine ? "created" : "assigned",
            reviewRequested: !d.mine && d.reviewers.contains { $0.who.me }, author: d.author?.name ?? "",
            branch: d.branch, base: d.base, draft: d.draft, fork: d.fork, conflicts: d.conflicts, checks: nil,
            review: nil, comments: nil, updated: d.updated)
    }

    /// The ticket this opens: its row in `inbox` if it has one, so it is the
    /// same ticket the inbox marks; otherwise read from its tracker.
    public func task(in inbox: Inbox?, tracker: StoredTracker) async throws -> TrackerTask? {
        guard case let .ticket(name, kind, key) = self else { return nil }
        // A card's id is `{account}/{number}`, where its link says `#`.
        let id = kind == "fizzy" ? key.replacingOccurrences(of: "#", with: "/") : key
        if let row = inbox?.tasks.first(where: { $0.tracker == name && $0.id == id }) { return row }
        return Self.task(of: try await TrackerCore.issue(tracker, key: key), id: id)
    }

    /// The pull request this opens: its row in `inbox` if it has one,
    /// otherwise read from its tracker.
    public func pull(in inbox: Inbox?, tracker: StoredTracker) async throws -> PullRequestSummary? {
        guard case let .pull(name, _, repo, id) = self else { return nil }
        if let row = ((inbox?.pulls ?? []) + (inbox?.others ?? [])).first(where: {
            $0.tracker == name && $0.id == id && $0.repo.lowercased() == repo.lowercased()
        }) {
            return row
        }
        return Self.summary(of: try await TrackerCore.pull(tracker, repo: repo, id: id))
    }

    /// The tracker it is read with.
    public var tracker: String {
        switch self {
        case let .ticket(tracker, _, _), let .pull(tracker, _, _, _): tracker
        }
    }
}

// MARK: Reading an address

/// `https://Acme.atlassian.net:443/browse/X` → `acme.atlassian.net:443`: what
/// two addresses are compared by. A bare host is one.
private func hostOf(_ url: String) -> String? {
    let rest = url.range(of: "://").map { url[$0.upperBound...] } ?? Substring(url)
    let host = rest.prefix { $0 != "/" && $0 != "?" && $0 != "#" }.lowercased()
    return host.isEmpty ? nil : host
}

/// The address with its scheme and host, query and fragment cut off.
private func pathPart(_ url: String) -> Substring {
    let rest = url.range(of: "://").map { url[$0.upperBound...] } ?? Substring(url)
    return rest.prefix { $0 != "?" && $0 != "#" }
}

/// The path's segments, without the host or any empty one.
private func segments(_ url: String) -> [String] {
    pathPart(url).split(separator: "/", omittingEmptySubsequences: false).dropFirst()
        .filter { !$0.isEmpty }.map(String.init)
}

/// Where a GitHub tracker's pages are: github.com, or its server.
private func githubWeb(_ t: TrackerSource) -> String {
    guard let site = t.site else { return "https://github.com" }
    return String(site.reversed().drop { $0 == "/" }.reversed())
}

/// A Fizzy tracker's site: its own, or 37signals'. A bare host is HTTPS.
private func fizzySite(_ t: TrackerSource) -> String {
    let site = t.site ?? "https://app.fizzy.do"
    return site.contains("://") ? site : "https://\(site)"
}

private func isNumber(_ s: String) -> Bool {
    !s.isEmpty && s.count <= 12 && s.allSatisfy { $0.isASCII && $0.isNumber }
}

/// `https://{host}/{owner}/{repo}/pull/{number}`, and anything after the
/// number. Any host: which ones are GitHub is for the trackers to say.
private func githubLink(_ url: String) -> (host: String, owner: String, repo: String, number: String)? {
    let parts = pathPart(url).split(separator: "/", omittingEmptySubsequences: false).map(String.init)
    guard parts.count >= 5 else { return nil }
    let host = parts[0].lowercased()
    let name = { (s: String) in
        !s.isEmpty && s != "." && s != ".."
            && s.unicodeScalars.allSatisfy { $0.isASCII && (CharacterSet.alphanumerics.contains($0) || "-_.".unicodeScalars.contains($0)) }
    }
    guard !host.isEmpty, parts[3] == "pull", name(parts[1]), name(parts[2]), isNumber(parts[4]),
          let n = UInt64(parts[4]) else { return nil }
    return (host, parts[1], parts[2], String(n))
}

/// `https://dev.azure.com/{org}/{project}/_git/{repo}/pullrequest/{n}`, or the
/// older `https://{org}.visualstudio.com/{project}/_git/...`.
private func azureLink(_ url: String) -> (org: String, project: String, repo: String, id: String)? {
    var parts = pathPart(url).split(separator: "/", omittingEmptySubsequences: false).map(String.init)
    guard !parts.isEmpty else { return nil }
    let host = parts.removeFirst().lowercased()
    let org: String
    if host == "dev.azure.com" {
        guard !parts.isEmpty else { return nil }
        org = parts.removeFirst()
    } else if host.hasSuffix(".visualstudio.com") {
        org = String(host.dropLast(".visualstudio.com".count))
    } else {
        return nil
    }
    guard let git = parts.firstIndex(of: "_git"), git > 0, parts.count > git + 3,
          parts[git + 2].lowercased() == "pullrequest", isNumber(parts[git + 3]),
          let id = UInt64(parts[git + 3]) else { return nil }
    let decode = { (s: String) in s.removingPercentEncoding ?? s }
    return (decode(org), decode(parts[git - 1]), decode(parts[git + 1]), String(id))
}

/// The ticket a Jira page is about: `/browse/WEB-12`, a project's issue list
/// at `…/issues/WEB-12`, or a board with one open, `?selectedIssue=`.
private func jiraKey(_ url: String, _ path: [String]) -> String? {
    let after = { (word: String) -> String? in
        guard let i = path.firstIndex(where: { $0.lowercased() == word }), i + 1 < path.count,
              isJiraKey(path[i + 1]) else { return nil }
        return path[i + 1]
    }
    if let k = after("browse") ?? after("issues") { return k.uppercased() }
    guard let q = url.firstIndex(of: "?") else { return nil }
    let query = url[url.index(after: q)...].prefix { $0 != "#" }
    for pair in query.split(separator: "&") {
        let kv = pair.split(separator: "=", maxSplits: 1, omittingEmptySubsequences: false)
        if kv.count == 2, kv[0] == "selectedIssue" {
            return isJiraKey(String(kv[1])) ? kv[1].uppercased() : nil
        }
    }
    return nil
}

/// `WEB-12`: a project key, a letter then letters, digits or underscores, and
/// a number.
private func isJiraKey(_ s: String) -> Bool {
    guard let dash = s.lastIndex(of: "-") else { return false }
    let project = s[..<dash]
    guard let first = project.first, first.isASCII, first.isLetter else { return false }
    return project.allSatisfy { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "_") }
        && isNumber(String(s[s.index(after: dash)...]))
}
