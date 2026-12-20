// The Rust side, as functions.
//
// Every type here is generated from the Rust that produces it -- see
// `scripts/gen-bindings.sh` -- so there is no second copy of a message to keep
// in step. `invoke` names have to match `main.rs`'s command names, which is the
// one string pair in this application that a compiler cannot check.

import { invoke } from "@tauri-apps/api/core";

import { friendly } from "./errors";

import type { CloudAccount } from "./gen/CloudAccount";
import type { CloudDevice } from "./gen/CloudDevice";
import type { CloudStatus } from "./gen/CloudStatus";
import type { ChatEntry } from "./gen/ChatEntry";
import type { Comment } from "./gen/Comment";
import type { Review } from "./gen/Review";
import type { ReviewChange } from "./gen/ReviewChange";
import type { ReviewDraft } from "./gen/ReviewDraft";
import type { FailureKind } from "./gen/FailureKind";
import type { Inbox } from "./gen/Inbox";
import type { Issue } from "./gen/Issue";
import type { IssueImage } from "./gen/IssueImage";
import type { Picture } from "./gen/Picture";
import type { PullDetail } from "./gen/PullDetail";
import type { PullMerge } from "./gen/PullMerge";
import type { PullCheckRun } from "./gen/PullCheckRun";
import type { PullCommit } from "./gen/PullCommit";
import type { PullFile } from "./gen/PullFile";
import type { PullFiles } from "./gen/PullFiles";
import type { PullLine } from "./gen/PullLine";
import type { PullVerdict } from "./gen/PullVerdict";
import type { PullPublished } from "./gen/PullPublished";
import type { PullSubmission } from "./gen/PullSubmission";
import type { EditForm } from "./gen/EditForm";
import type { FieldChange } from "./gen/FieldChange";
import type { Transition } from "./gen/Transition";
import type { UserChoice } from "./gen/UserChoice";
import type { Integrations } from "./gen/Integrations";
import type { ConfiguredTracker } from "./gen/ConfiguredTracker";
import type { Tracker } from "./gen/Tracker";
import type { TrackerLink } from "./gen/TrackerLink";
import type { PullRequest } from "./gen/PullRequest";
import type { Task } from "./gen/Task";
import type { McpOp } from "./gen/McpOp";
import type { Dir } from "./gen/Dir";
import type { FeedEvent } from "./gen/FeedEvent";
import type { Against } from "./gen/Against";
import type { FileDiff } from "./gen/FileDiff";
import type { FileText } from "./gen/FileText";
import type { FoundPaths } from "./gen/FoundPaths";
import type { TailText } from "./gen/TailText";
import type { GitOp } from "./gen/GitOp";
import type { Status as GitStatus } from "./gen/Status";
import type { NewComment } from "./gen/NewComment";
import type { Picked } from "./gen/Picked";
import type { Listing } from "./gen/Listing";
import type { Loopback } from "./gen/Loopback";
import type { PortsView } from "./gen/PortsView";
import type { NewOptions } from "./gen/NewOptions";
import type { NewProject } from "./gen/NewProject";
import type { Project } from "./gen/Project";
import type { QueueView } from "./gen/QueueView";
import type { Repeat } from "./gen/Repeat";
import type { ProjectDefaults } from "./gen/ProjectDefaults";
import type { NewSession } from "./gen/NewSession";
import type { Poll } from "./gen/Poll";
import type { Session } from "./gen/Session";
import type { TriageChange } from "./gen/TriageChange";
import type { GroupChange } from "./gen/GroupChange";
import type { Route } from "./gen/Route";
import type { AgentAuthOp } from "./gen/AgentAuthOp";
import type { Settings } from "./gen/Settings";
import type { SettingsView } from "./gen/SettingsView";
import type { UpdateView } from "./gen/UpdateView";
import type { View as PolicyView } from "./gen/View";

export type ServerSummary = { name: string; address: string };

/// What `connect` answers with: the server just paired, the list it is now in,
/// and the version of the `hurad` that answered -- see `Paired` in main.rs.
export type Paired = { server: ServerSummary; servers: ServerSummary[]; version: string };

/// A chat session's conversations, and the one just opened when that is what
/// was asked: `Chats` in main.rs.
export type Chats = { chats: string[]; opened: string | null };
/// One entry of a kept conversation that matched a search: `Hit` in
/// `hura_client::history`. Hand-written for the reason `Chats` is: it is the
/// desktop's own, and nothing else speaks it.
export type HistoryHit = {
  server: string;
  session: string;
  /// Which of the sessions by that name, for `historyTranscript`.
  session_key: string;
  title: string | null;
  project: string | null;
  /// The session has been removed, so the conversation is only kept here.
  removed: boolean;
  conv: string;
  conv_key: string;
  /// The conversation has ended, or its host started it again.
  ended: boolean;
  seq: number;
  at: number;
  role: "you" | "claude" | "agent" | "shell" | "error";
  snippet: string;
  tools: string[];
  files: string[];
};
export type HistoryFound = { hits: HistoryHit[]; more: boolean };

/// A worktree's shells, and whether its agent is running beside them: `Shells`
/// in main.rs.
export type Shells = { shells: string[]; agent: boolean };

/// Hand-written because it is the bridge's own shape rather than a message: see
/// `GitAnswer` in main.rs. Both halves are generated types.
export type GitAnswer = { said: string; status: GitStatus };

/// This window's version and, when a server is named, that server's. See
/// `About` in main.rs.
export type About = {
  desktop: string;
  updater: boolean;
  protocol: number;
  server_version: string | null;
  server_protocol: number | null;
  server_error: string | null;
};

/// A port inside a sandbox, on this machine's loopback. See `previews.rs`.
export type Preview = {
  session: string;
  port: number;
  local: number;
  url: string;
  /// Connections open through it from this machine.
  connections: number;
};

export const api = {
  previews: (server: string) => invoke<Preview[]>("previews", { server }),
  previewOpen: (server: string, session: string, port: number, host: Loopback) =>
    invoke<Preview>("preview_open", { server, session, port, host }),
  /// The sandbox's ports as the server sees them: who holds each, and the
  /// forwards it is running for previews.
  ports: (server: string, session: string) => invoke<PortsView>("ports", { server, session }),
  /// Stop a preview here and the server's forward behind it.
  previewStop: (server: string, session: string, port: number) =>
    invoke<PortsView>("preview_stop", { server, session, port }),
  /// Stop the process listening on the port, inside the sandbox.
  killPort: (server: string, session: string, port: number) =>
    invoke<PortsView>("kill_port", { server, session, port }),
  /// Stop one process inside the sandbox, by pid.
  killProcess: (server: string, session: string, pid: number) =>
    invoke<PortsView>("kill_process", { server, session, pid }),
  about: (server: string | null) => invoke<About>("about", { server }),
  serverUpdateStatus: (server: string) => invoke<UpdateView>("server_update_status", { server }),
  serverUpdate: (server: string) => invoke<UpdateView>("server_update", { server }),
  /// Resolves with the version the server came back as, once it answers again.
  serverRestart: (server: string) => invoke<string>("server_restart", { server }),
  servers: () => invoke<ServerSummary[]>("servers"),
  // Pairing, which the CLI spells `hura connect` and `hura remotes --forget`.
  // Same checks either way: both call `hura_client::pair`.
  connect: (pairing: string, name: string | null) =>
    invoke<Paired>("connect", { pairing, name }),
  forget: (name: string) => invoke<ServerSummary[]>("forget", { name }),
  sessions: (server: string) => invoke<Session[]>("sessions", { server }),
  /// End a session and delete its sandbox. Answers with the list that is left.
  destroy: (server: string, name: string) =>
    invoke<Session[]>("destroy", { server, name }),
  /// Rename a session. A blank title takes it away, and the slug shows.
  retitle: (server: string, name: string, title: string) =>
    invoke<Session[]>("retitle", { server, name, title }),
  /// Put one project's sessions in this order. Answers with the list.
  reorderSessions: (server: string, names: string[]) =>
    invoke<Session[]>("reorder_sessions", { server, names }),
  /// Pin, settle or snooze a session, or undo one. Answers with the list.
  triage: (server: string, name: string, change: TriageChange) =>
    invoke<Session[]>("triage", { server, name, change }),
  /// Put sessions in one of their project's groups, or `null` for none.
  /// Answers with the list.
  setGroup: (server: string, names: string[], group: string | null) =>
    invoke<Session[]>("set_group", { server, names, group }),
  poll: (server: string, name: string) => invoke<Poll>("poll", { server, name }),
  policy: (server: string, name: string) => invoke<PolicyView>("policy", { server, name }),
  events: (server: string, name: string) => invoke<FeedEvent[]>("events", { server, name }),
  // Changing what a running session may reach. Each answers with the policy
  // re-read, so the panes say what the sandbox has rather than what was asked.
  // `everywhere` also writes the global list every new session starts from.
  allow: (server: string, name: string, endpoint: string, everywhere: boolean) =>
    invoke<PolicyView>("allow", { server, name, endpoint, everywhere }),
  // Only these methods and paths of the endpoint. A request of its own, so an
  // older `hurad` refuses it rather than opening the whole host.
  allowPaths: (server: string, name: string, endpoint: string, routes: Route[], everywhere: boolean) =>
    invoke<PolicyView>("allow_paths", { server, name, endpoint, routes, everywhere }),
  // A deny, which outranks every allow on the sandbox.
  block: (server: string, name: string, endpoint: string, everywhere: boolean) =>
    invoke<PolicyView>("block", { server, name, endpoint, everywhere }),
  // Off the global lists only; no sandbox is touched.
  unlist: (server: string, name: string, endpoint: string) =>
    invoke<PolicyView>("unlist", { server, name, endpoint }),
  // Read each request to an endpoint, so a refused one names its path. Opens
  // nothing; removing the rule `watching` names stops it.
  watch: (server: string, name: string, endpoint: string) =>
    invoke<PolicyView>("watch_requests", { server, name, endpoint }),
  // One of the session's own rules, by its id: how any change here is undone.
  removeRule: (server: string, name: string, id: string) =>
    invoke<PolicyView>("remove_rule", { server, name, id }),
  diff: (server: string, name: string) => invoke<string>("diff", { server, name }),

  // The working copy, read-only: the agent owns it. One directory at a time,
  // as the tree is expanded -- every listing is an exec into the sandbox.
  files: (server: string, name: string, path: string) =>
    invoke<Dir>("files", { server, name, path }),
  file: (server: string, name: string, path: string) =>
    invoke<FileText>("file", { server, name, path }),
  /// Paths in a worktree's working copy that fit what follows an `@` in the
  /// composer, best first.
  findFiles: (server: string, name: string, query: string) =>
    invoke<FoundPaths>("find_files", { server, name, query }),
  /// The end of a file in the sandbox: a background command's output.
  tailFile: (server: string, name: string, path: string) =>
    invoke<TailText>("tail_file", { server, name, path }),
  /// An image a reply names, absolute anywhere in the sandbox or relative to
  /// the working copy. Refused for anything that is not an image.
  picture: (server: string, name: string, path: string) =>
    invoke<Picture>("picture", { server, name, path }),
  /// A file out of the sandbox, whole, into the Downloads folder: where it was
  /// saved. Relative to the working copy, or absolute anywhere in the sandbox.
  download: (server: string, name: string, path: string) =>
    invoke<string>("download", { server, name, path }),

  // Git. Every mutation answers with what git said *and* the status
  // afterwards, re-read rather than assumed: the agent is editing while this
  // runs, so the status after a stage is not the status before it plus one.
  gitStatus: (server: string, name: string) =>
    invoke<GitAnswer>("git_status", { server, name }),
  git: (server: string, name: string, action: GitOp) =>
    invoke<GitAnswer>("git", { server, name, action }),
  gitDiff: (server: string, name: string, path: string, against: Against) =>
    invoke<FileDiff>("git_diff", { server, name, path, against }),

  // Shells beside the agent, in the same sandbox under the same policy. What
  // exists is asked of the sandbox rather than remembered here, so a shell
  // survives this window closing. Each answers with whether the agent is
  // still running too: a terminal session's can be closed, and started again.
  shells: (server: string, name: string) => invoke<Shells>("shells", { server, name }),
  /// `run` is typed into the new shell once it is up: a project's script.
  newShell: (server: string, name: string, run: string | null = null) =>
    invoke<Shells>("new_shell", { server, name, run }),
  killShell: (server: string, name: string, tmux: string) =>
    invoke<Shells>("kill_shell", { server, name, tmux }),
  newAgent: (server: string, name: string) => invoke<Shells>("new_agent", { server, name }),

  // A chat session's conversations, asked of the host in the sandbox for the
  // reason the shells are asked of tmux. Opening one answers with the list and
  // its name, which the host chose.
  chats: (server: string, name: string) => invoke<Chats>("chats", { server, name }),
  /// Another conversation. With `fork`, starting from that one's context (a
  /// side chat); with `at` as well, only up to that assistant message (an
  /// earlier message edited).
  newChat: (server: string, name: string, fork: string | null = null, at: string | null = null) =>
    invoke<Chats>("new_chat", { server, name, fork, at }),
  closeChat: (server: string, name: string, conv: string) =>
    invoke<Chats>("close_chat", { server, name, conv }),

  // Every conversation this machine has seen, kept as it passed: see
  // `hura_client::history`. Searched, read back whole once it is nowhere
  // else, and caught up with what a session's hosts have that no pane saw.
  historySearch: (query: string) => invoke<HistoryFound>("history_search", { query }),
  historyTranscript: (server: string, sessionKey: string, convKey: string) =>
    invoke<ChatEntry[]>("history_transcript", { server, sessionKey, convKey }),
  historyCatchUp: (server: string, name: string) => invoke<void>("history_catch_up", { server, name }),

  // The review. Kept on the server, per session, so an unsent one survives the
  // window closing -- see `hura_core::comments`.
  comments: (server: string, name: string) => invoke<Comment[]>("comments", { server, name }),
  comment: (server: string, name: string, comment: NewComment) =>
    invoke<Comment[]>("comment", { server, name, comment }),
  uncomment: (server: string, name: string, id: number) =>
    invoke<Comment[]>("uncomment", { server, name, id }),
  sendComments: (server: string, name: string) =>
    invoke<string>("send_comments", { server, name }),
  // What a pull request's reviewers said, to the agent of the session that
  // owns it: the comments it has not been sent before, in the review's format.
  // Answers with the message, empty when there was nothing new to say.
  sendPullComments: (server: string, name: string, tracker: string, repo: string, id: string) =>
    invoke<string>("send_pull_comments", { server, name, tracker, repo, id }),
  /// A review session's drafts, as its agent filed them and you changed them.
  review: (server: string, name: string) => invoke<Review>("review", { server, name }),
  changeReview: (server: string, name: string, change: ReviewChange) =>
    invoke<ReviewDraft | null>("change_review", { server, name, change }),

  // Projects: the repositories someone has decided to work on, which is what
  // the tree groups worktrees under.
  projects: (server: string) => invoke<Project[]>("projects", { server }),
  newProject: (server: string, project: NewProject) =>
    invoke<Project[]>("new_project", { server, project }),
  forgetProject: (server: string, name: string) =>
    invoke<Project[]>("forget_project", { server, name }),
  reorderProjects: (server: string, names: string[]) =>
    invoke<Project[]>("reorder_projects", { server, names }),
  /// Make, rename or remove one of a project's groups. Answers with the
  /// projects.
  group: (server: string, project: string, change: GroupChange) =>
    invoke<Project[]>("group", { server, project, change }),
  /// What a project's new worktrees start with, over the server's defaults.
  setProjectDefaults: (server: string, name: string, defaults: ProjectDefaults) =>
    invoke<Project[]>("set_project_defaults", { server, name, defaults }),

  // The create flow. `repos` and `inspect` answer about the *server's* disk:
  // a checkout is only a way of naming a remote, but which checkouts exist is a
  // fact about the machine that will do the cloning.
  repos: (server: string) => invoke<Listing>("repos", { server }),
  inspect: (server: string, path: string, branch: string | null) =>
    invoke<Picked>("inspect", { server, path, branch }),
  newOptions: (server: string) => invoke<NewOptions>("new_options", { server }),
  create: (server: string, session: NewSession) => invoke<string>("create", { server, session }),

  // What is waiting on a server: sessions to start, at a time or once the
  // queue has room, and messages for a session's agent. `at` is seconds since
  // the epoch; null is "when there is room" or "when its turn ends".
  queue: (server: string) => invoke<QueueView>("queue", { server }),
  /// With `repeat`, a template that starts a copy each time it comes round.
  enqueue: (server: string, session: NewSession, at: number | null, repeat: Repeat | null = null) =>
    invoke<QueueView>("enqueue", { server, session, at, repeat }),
  unqueue: (server: string, id: number) => invoke<QueueView>("unqueue", { server, id }),
  startQueued: (server: string, id: number) => invoke<QueueView>("start_queued", { server, id }),
  queueMessage: (server: string, name: string, text: string, at: number | null, repeat: Repeat | null = null) =>
    invoke<QueueView>("queue_message", { server, name, text, at, repeat }),

  // What the server holds on your sessions' behalf. Every action answers with
  // the whole view, re-read: a secret is usually what a container was waiting
  // for, so the rest of the screen changes when one is stored.
  integrations: (server: string) => invoke<Integrations>("integrations", { server }),
  mcp: (server: string, name: string, action: McpOp) =>
    invoke<Integrations>("mcp", { server, name, action }),
  // The value goes one way: there is no command that reads one back.
  secret: (server: string, name: string, value: string | null) =>
    invoke<Integrations>("secret", { server, name, value }),
  // Read and packed on the Rust side of the bridge, because `~/.claude/skills`
  // is on *this* machine and a webview cannot see it.
  uploadSkills: (server: string) => invoke<Integrations>("upload_skills", { server }),
  forgetSkill: (server: string, name: string) =>
    invoke<Integrations>("forget_skill", { server, name }),
  mySkills: () => invoke<string[]>("my_skills"),
  // Trackers live in the hura cloud account, tokens included, and are never
  // sent to a hura server. Each change answers with the whole list, which
  // says whether each has a token and never what it is; signed out, none.
  trackers: () => invoke<ConfiguredTracker[]>("trackers"),
  addTracker: (tracker: Tracker, token: string | null) =>
    invoke<ConfiguredTracker[]>("add_tracker", { tracker, token }),
  setTrackerToken: (name: string, token: string) =>
    invoke<ConfiguredTracker[]>("set_tracker_token", { name, token }),
  editTracker: (name: string, tracker: Tracker) =>
    invoke<ConfiguredTracker[]>("edit_tracker", { name, tracker }),
  forgetTracker: (name: string) => invoke<ConfiguredTracker[]>("forget_tracker", { name }),

  // hura cloud: the tracker calls above and below act on the account's
  // trackers, and need it signed in. The session is kept on this machine by
  // the Rust side; the window only ever sees who it is.
  cloudStatus: () => invoke<CloudStatus | null>("cloud_status"),
  cloudSendCode: (email: string) => invoke<void>("cloud_send_code", { email }),
  cloudVerify: (email: string, code: string) =>
    invoke<CloudStatus>("cloud_verify", { email, code }),
  // Signing in with Apple in the system's browser: answers once the browser
  // comes back; cancelling stops the wait.
  cloudSignInWithApple: () => invoke<CloudStatus>("cloud_sign_in_with_apple"),
  cloudCancelApple: () => invoke<void>("cloud_cancel_apple"),
  cloudSignOut: () => invoke<void>("cloud_sign_out"),
  cloudAccount: () => invoke<CloudAccount>("cloud_account"),
  cloudDevices: () => invoke<CloudDevice[]>("cloud_devices"),
  // The account as JSON, saved in Downloads: answers where. Deleting it is
  // on every device and for good, and signs this computer out.
  cloudExport: () => invoke<string>("cloud_export"),
  // Stripe in the browser: subscribing, or managing what was bought.
  cloudBilling: (manage: boolean) => invoke<void>("cloud_billing", { manage }),
  cloudDeleteAccount: () => invoke<void>("cloud_delete_account"),
  cloudSignOutDevice: (id: string) => invoke<CloudDevice[]>("cloud_sign_out_device", { id }),
  // The inbox was looked at here, with these waiting (`tracker/id`): signed
  // in, the account's phones clear what they showed. Nothing signed out.
  cloudSetSeen: (items: string[]) => invoke<void>("cloud_set_seen", { items }),
  // Connecting a tracker through its own sign-in, in the browser: which can
  // be, and where to send the browser for one.
  cloudConnectable: () => invoke<string[]>("cloud_connectable"),
  cloudConnect: (provider: string) => invoke<string>("cloud_connect", { provider }),

  // What is yours on every tracker, tickets and pull requests, as hura cloud
  // reads them; nothing while signed out. The server is asked only for its branch prefix, so a ticket
  // suggests the branch its session will get.
  tickets: (server: string | null) => invoke<Inbox>("tickets", { server }),
  // One of them in full, from the same place with the same token.
  ticket: (tracker: string, key: string) => invoke<Issue>("ticket", { tracker, key }),
  // What a link opens in the window, matched against the trackers it has.
  trackerLinks: (url: string, trackers: Tracker[]) =>
    invoke<TrackerLink[]>("tracker_links", { url, trackers }),
  // A ticket a link opened, as its sidebar row would be.
  linkedTicket: (server: string | null, tracker: string, key: string) =>
    invoke<Task>("linked_ticket", { server, tracker, key }),
  // A pull request a link opened, as its sidebar row would be.
  linkedPull: (tracker: string, repo: string, id: string) =>
    invoke<PullRequest>("linked_pull", { tracker, repo, id }),
  // One of its images, by the attachment id its document block carries.
  ticketImage: (tracker: string, id: string) => invoke<IssueImage>("ticket_image", { tracker, id }),
  // Changing a Jira ticket, with the same token: its fields, its status, its
  // comments. Each answers with nothing; the ticket is read again after.
  editForm: (tracker: string, key: string) => invoke<EditForm>("edit_form", { tracker, key }),
  saveTicket: (tracker: string, key: string, changes: FieldChange[]) =>
    invoke<void>("save_ticket", { tracker, key, changes }),
  transitions: (tracker: string, key: string) =>
    invoke<Transition[]>("transitions", { tracker, key }),
  transition: (tracker: string, key: string, id: string) =>
    invoke<void>("transition", { tracker, key, id }),
  /// Pick a ticket's review off a Jira tracker's review queue: you as its
  /// reviewer, and the ticket moved on.
  reviewPick: (tracker: string, key: string) => invoke<void>("review_pick", { tracker, key }),
  addComment: (tracker: string, key: string, markdown: string) =>
    invoke<void>("add_comment", { tracker, key, markdown }),
  editComment: (tracker: string, key: string, id: string, markdown: string) =>
    invoke<void>("edit_comment", { tracker, key, id, markdown }),
  deleteComment: (tracker: string, key: string, id: string) =>
    invoke<void>("delete_comment", { tracker, key, id }),
  users: (tracker: string, key: string, query: string, assignable: boolean) =>
    invoke<UserChoice[]>("users", { tracker, key, query, assignable }),

  // A pull request, read in full and reviewed, with the tracker's own token.
  // `repo` is `owner/name` on GitHub; Azure DevOps finds a pull request by its
  // number and ignores it. A file's two sides are asked for with what
  // `pullFiles` answered, which on Azure DevOps names the repository by id.
  pull: (tracker: string, repo: string, id: string) =>
    invoke<PullDetail>("pull", { tracker, repo, id }),
  // An image in a pull request's text, by the URL it names there.
  pullImage: (tracker: string, url: string) => invoke<IssueImage>("pull_image", { tracker, url }),
  // A person's picture, by the URL their `avatar` names.
  avatar: (tracker: string, url: string) => invoke<IssueImage>("avatar", { tracker, url }),
  /// One of its checks, by its `run`, and that run's steps: GitHub only.
  pullCheck: (tracker: string, id: string, run: string) =>
    invoke<PullCheckRun>("pull_check", { tracker, id, run }),
  pullFiles: (tracker: string, repo: string, id: string) =>
    invoke<PullFiles>("pull_files", { tracker, repo, id }),
  /// The commits on its branch, oldest first.
  pullCommits: (tracker: string, repo: string, id: string) =>
    invoke<PullCommit[]>("pull_commits", { tracker, repo, id }),
  /// What a run of its commits changes, `from` to `to` (the same one for a
  /// single commit), from the commit before `from`.
  pullCommitFiles: (tracker: string, repo: string, id: string, from: string, to: string) =>
    invoke<PullFiles>("pull_commit_files", { tracker, repo, id, from, to }),
  pullFile: (tracker: string, files: PullFiles, file: PullFile) =>
    invoke<FileDiff>("pull_file", {
      tracker,
      repo: files.repo,
      base: files.base,
      head: files.head,
      file,
    }),
  pullComment: (tracker: string, repo: string, id: string, body: string, thread: string | null) =>
    invoke<void>("pull_comment", { tracker, repo, id, body, thread }),
  pullLineComment: (tracker: string, repo: string, id: string, body: string, on: PullLine) =>
    invoke<void>("pull_line_comment", { tracker, repo, id, body, on }),
  /// `comment` is a `PullComment.id`.
  pullEditComment: (tracker: string, repo: string, id: string, comment: string, body: string) =>
    invoke<void>("pull_edit_comment", { tracker, repo, id, comment, body }),
  pullDeleteComment: (tracker: string, repo: string, id: string, comment: string) =>
    invoke<void>("pull_delete_comment", { tracker, repo, id, comment }),
  /// `thread` is a `PullThread.resolve`; `resolved` false opens it again.
  pullResolve: (tracker: string, id: string, thread: string, resolved: boolean) =>
    invoke<void>("pull_resolve", { tracker, id, thread, resolved }),
  pullVote: (tracker: string, repo: string, id: string, verdict: PullVerdict, body: string) =>
    invoke<void>("pull_vote", { tracker, repo, id, verdict, body }),
  /// A review with its comments, published in one go. Says which comments
  /// are on the forge, and why it stopped if it did.
  pullReview: (tracker: string, repo: string, id: string, review: PullSubmission) =>
    invoke<PullPublished>("pull_review", { tracker, repo, id, review }),
  pullMerge: (tracker: string, repo: string, id: string, how: PullMerge, head: string | null, deleteBranch: boolean) =>
    invoke<void>("pull_merge", { tracker, repo, id, how, head, deleteBranch }),
  pullAutoMerge: (tracker: string, repo: string, id: string, how: PullMerge | null, deleteBranch: boolean) =>
    invoke<void>("pull_auto_merge", { tracker, repo, id, how, deleteBranch }),

  // The editable defaults in the server's config file. The server's, because
  // `branch_prefix` names the branch of every session on that machine and a
  // window holding its own copy would be a second convention. What is this
  // window's -- sidebar widths, the refresh interval -- is in `prefs.ts` and
  // never crosses the bridge at all.
  //
  // The write answers with the file re-read, like the integrations screen:
  // a cleared field comes back as an absent key and an absent key reads as the
  // built-in default, so what was saved is not what was sent.
  settings: (server: string) => invoke<SettingsView>("settings", { server }),
  setSettings: (server: string, settings: Settings) =>
    invoke<SettingsView>("set_settings", { server, settings }),
  // Sign the server in for an agent, or out. Answers with the settings view,
  // whose `agents` says where it got to; the token stays on the server.
  agentAuth: (server: string, agent: string, action: AgentAuthOp) =>
    invoke<SettingsView>("agent_auth", { server, agent, action }),
};

/// A rejected command, as the bridge sends it: see `Failed` in main.rs.
///
/// The message is written for a person and is shown rather than interpreted.
/// The kind is the one thing worth branching on.
export type Failed = { kind: FailureKind; message: string };

function isFailed(e: unknown): e is Failed {
  return typeof e === "object" && e !== null && "kind" in e && "message" in e;
}

/// What kind of failure this was, or `null` for anything that did not come
/// from the bridge.
export function kindOf(e: unknown): FailureKind | null {
  return isFailed(e) ? e.kind : null;
}

/// A command's rejection, as a short sentence for a person: see `friendly`.
/// What it said in full is `detailOf`, and goes to the console too, so a
/// failure shortened here can still be looked into.
export function messageOf(e: unknown): string {
  const detail = detailOf(e);
  const short = friendly(detail);
  if (short !== detail) console.warn(`${short} -- ${detail}`);
  return short;
}

/// A command's rejection in full, as the server or the bridge wrote it.
/// Anything that is not one is a bug in the bridge, and the console is where
/// its insides belong -- a JSON dump in the window is the one thing less
/// useful than "[object Object]".
export function detailOf(e: unknown): string {
  if (isFailed(e)) return sentence(e.message);
  if (typeof e === "string") return sentence(e);
  if (e instanceof Error) return sentence(e.message);
  console.error("an unexpected failure", e);
  return "Something went wrong that this window did not expect.";
}

/// The server writes its failures as clauses -- `could not reach the server`,
/// `no session named x` -- because they are composed into each other before
/// they get here. Shown on their own they are sentences, and start like one.
///
/// Not when the first word is hura's own, which is lowercase everywhere, or a
/// name in backticks, which is quoted exactly.
function sentence(message: string): string {
  if (!/^[a-z]/.test(message) || /^hura/.test(message)) return message;
  return message[0].toUpperCase() + message.slice(1);
}
