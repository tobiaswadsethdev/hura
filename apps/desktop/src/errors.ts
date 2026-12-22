// What a failure says, in words for the person reading the window.
//
// The server and the bridge write their failures as chains of clauses --
// `could not reach the server at 127.0.0.1:7433: Connection refused (os error
// 61)` -- which say exactly where it went wrong and are too long and too
// technical to put above a composer. This turns the ones that come up into a
// short sentence, and keeps the rest short; the whole text is still there for
// whoever asks for it (`detail`).

/// A known failure: what it looks like, and what to say instead.
type Rule = [RegExp, string];

/// The first that matches wins, so the specific go before the general.
const RULES: Rule[] = [
  [/hura-agent is not running/i, "The agent isn't running in this session."],
  [/could not reach the forward|could not start a forward/i, "Can't reach the agent in its sandbox."],
  [/could not reach hura cloud/i, "Can't reach hura cloud. Check your internet connection."],
  [/could not find a computer called/i, "Can't find the server's address. Check the network or the pairing."],
  [/the server presented certificate/i, "The server's certificate has changed. Pair with it again."],
  [/did not accept this computer's token/i, "The server no longer accepts this pairing. Pair with it again."],
  [/stopped answering|could not reach the server.*timed out/i, "The server isn't answering."],
  [/could not reach the server.*(network is unreachable|no route to host)/i, "The network is unreachable."],
  [/could not reach the server|^connection refused|^econnrefused/i, "Can't connect to the server. Is hurad running?"],
  [
    /the connection (to the server )?(broke|ended|has ended)|^connection reset|^disconnected$/i,
    "Lost the connection to the server.",
  ],
];

/// Longer than this and a message is cut to its first clause.
const LONG = 140;

/// A failure as a short sentence: a known one in plain words, an unknown one
/// cut to its outermost clause when it runs long, a short one as it was.
export function friendly(message: string): string {
  const text = message.trim();
  for (const [pattern, said] of RULES) if (pattern.test(text)) return said;
  if (text.length <= LONG) return text;
  // The chain reads outermost first, and the outermost clause is the one that
  // says what was being done: `could not create the session: …`.
  // A status code in front of it, `403: …`, says nothing on its own.
  const first = text.replace(/^\d{3}:\s+/, "").split(/:\s/)[0].replace(/\s*\(os error \d+\)/, "");
  const short = first.length <= LONG ? first : `${first.slice(0, LONG - 1).trimEnd()}…`;
  return /[.?!…]$/.test(short) ? short : `${short}.`;
}

/// Whether there is more to a message than `friendly` shows.
export function hasDetail(message: string): boolean {
  return friendly(message) !== message.trim();
}
