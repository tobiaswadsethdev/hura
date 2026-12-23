//! The half of the protocol that pushes: one websocket, several channels.
//!
//! `/rpc` answers a question. This is for the three things a client wants
//! *told*: what the agent's screen is doing, what the sandbox has just decided,
//! and the terminal itself. Polling all three over `/rpc` would be a request per
//! session per second per client, each one a TLS handshake, to say "nothing has
//! changed" nearly every time.
//!
//! **One connection, not one per channel.** A client watching four sessions
//! wants a terminal and a feed and a status for each; twelve sockets is twelve
//! handshakes, twelve token checks, and twelve things to notice have dropped.
//! Multiplexing costs an integer per frame and saves all of that -- and the
//! reconnect, when it comes, is one reconnect.
//!
//! Frames are JSON, like everything else here, so a connection stays readable in
//! a log. Terminal bytes are the exception that proves it: they are base64 in a
//! JSON string, because a PTY emits arbitrary bytes and a JSON string must be
//! valid UTF-8. A read that splits a multi-byte character mid-sequence -- which
//! happens constantly, since reads land wherever they land -- would otherwise be
//! unencodable, or worse, silently replaced.

use serde::{Deserialize, Serialize};

use hura_core::chat::{ChatCommand, ChatFrame};
use hura_core::events::Event;
use hura_core::ops::Poll;
pub use hura_core::ports::Loopback;

/// A channel within one connection, chosen by the client.
///
/// The client allocates these because it is the one that has to match a frame
/// to a pane. Ids are per connection and may be reused after a `Closed`.
pub type ChannelId = u32;

/// What a channel carries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Channel {
    /// A terminal in the sandbox: bytes in, bytes out.
    ///
    /// `tmux` names which one. `None` is the agent's own, which is what every
    /// client meant before there were others -- so an older one keeps working
    /// and the field is a default rather than a break.
    Terminal {
        session: String,
        #[serde(default)]
        tmux: Option<String>,
    },
    /// The allow/deny feed, as decisions are made.
    Events { session: String },
    /// What the agent is doing, and how far the working copy has moved.
    Status { session: String },
    /// One TCP connection to a port inside the sandbox: bytes in, bytes out,
    /// in the same `Input` and `Output` frames a terminal uses.
    ///
    /// One channel per connection rather than one per port, because a channel
    /// is already a byte pipe with an open and a close -- which is exactly
    /// what a connection is. A browser loading a dev server opens a handful of
    /// them at once, and each one ending is its own `Close`.
    ///
    /// The client is the one listening: it binds a port on its own loopback
    /// and turns every connection it accepts into one of these, so the
    /// service is reached over the paired, authenticated connection and is
    /// never exposed on any network.
    Port {
        session: String,
        port: u16,
        /// Which loopback the service listens on. A dev server bound to
        /// `localhost` under a recent Node listens on `::1` alone, and is
        /// unreachable at `127.0.0.1`.
        #[serde(default)]
        host: Loopback,
    },
    /// One conversation in a chat session: its transcript and then what
    /// happens in it, and the commands a person sends it.
    ///
    /// `since` is the last entry the client already has, so a channel opened
    /// again after the connection dropped is sent what it missed rather than
    /// the whole transcript twice.
    ///
    /// `fetch_pictures` says the client asks for a picture's bytes when it
    /// draws one (`ChatCommand::Picture`), so the replay leaves them out: a
    /// session that takes screenshots is mostly pictures, and a conversation
    /// opens with its old turns folded shut, their pictures unseen. A client
    /// that does not say is sent them whole, as every one before it was.
    ///
    /// `deflate` says the client takes a large frame deflated: a binary
    /// message whose bytes, inflated (raw DEFLATE, RFC 1951), are the text
    /// message it stands for. A transcript is mostly words said several times
    /// over, and comes to about a quarter. It holds for the connection from
    /// then on.
    Chat {
        session: String,
        conv: String,
        #[serde(default)]
        #[cfg_attr(feature = "ts", ts(type = "number"))]
        since: u64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[cfg_attr(feature = "ts", ts(optional, as = "Option<bool>"))]
        fetch_pictures: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[cfg_attr(feature = "ts", ts(optional, as = "Option<bool>"))]
        deflate: bool,
    },
}

impl Channel {
    pub fn session(&self) -> &str {
        match self {
            Channel::Terminal { session, .. }
            | Channel::Events { session }
            | Channel::Status { session }
            | Channel::Port { session, .. }
            | Channel::Chat { session, .. } => session,
        }
    }
}

/// Client to server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[serde(tag = "do", rename_all = "kebab-case")]
pub enum ClientFrame {
    Open {
        id: ChannelId,
        channel: Channel,
    },
    Close {
        id: ChannelId,
    },
    /// Keystrokes, base64 of the raw bytes -- or, on a port channel, what the
    /// client's connection sent.
    Input {
        id: ChannelId,
        data: String,
    },
    /// The terminal's new size. Sent on open as well as on every change: the
    /// server has no other way to know how wide the client's view is, and a
    /// tmux window keeps whatever size its last client had.
    Resize {
        id: ChannelId,
        cols: u16,
        rows: u16,
    },
    /// Something done in a conversation, on a chat channel.
    Chat {
        id: ChannelId,
        command: ChatCommand,
    },
}

/// Server to client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[serde(tag = "is", rename_all = "kebab-case")]
pub enum ServerFrame {
    /// The channel is live. Nothing before this belongs to it.
    Opened { id: ChannelId },
    /// Terminal output, base64 of the raw bytes -- or, on a port channel, what
    /// the service answered.
    Output { id: ChannelId, data: String },
    /// Decisions the sandbox runtime has made since the last of these.
    ///
    /// Newest first, matching what `/rpc` answers, and only the new ones: the
    /// first frame after `Opened` carries the recent log, and every frame after
    /// that carries the difference.
    Events { id: ChannelId, events: Vec<Event> },
    /// The agent's state, when it has changed.
    ///
    /// Boxed because it is by far the largest frame -- a pane capture, the
    /// usage, the listening ports -- and every other frame would otherwise be
    /// allocated at its size. Invisible on the wire.
    Status { id: ChannelId, poll: Box<Poll> },
    /// What the conversation on a chat channel said: the host's own frame,
    /// passed through.
    Chat { id: ChannelId, frame: ChatFrame },
    /// The channel has ended, for a reason worth showing when there is one.
    Closed {
        id: ChannelId,
        reason: Option<String>,
    },
}

impl ServerFrame {
    pub fn id(&self) -> ChannelId {
        match self {
            ServerFrame::Opened { id }
            | ServerFrame::Output { id, .. }
            | ServerFrame::Events { id, .. }
            | ServerFrame::Status { id, .. }
            | ServerFrame::Chat { id, .. }
            | ServerFrame::Closed { id, .. } => *id,
        }
    }
}

/// Raw bytes, as they travel inside a JSON string.
///
/// Standard base64 with padding. Shared by both ends rather than implemented at
/// each, because an encoder and a decoder that disagree about padding produce a
/// terminal that works until someone types a character of the wrong length.
pub mod bytes {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;

    pub fn encode(raw: &[u8]) -> String {
        STANDARD.encode(raw)
    }

    pub fn decode(text: &str) -> Option<Vec<u8>> {
        STANDARD.decode(text).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_says_what_it_is_by_name() {
        let f = ClientFrame::Open {
            id: 3,
            channel: Channel::Terminal {
                session: "readme-fix".into(),
                tmux: None,
            },
        };
        let v: serde_json::Value = serde_json::to_value(&f).unwrap();
        assert_eq!(v["do"], "open");
        assert_eq!(v["channel"]["kind"], "terminal");
        assert_eq!(v["channel"]["session"], "readme-fix");
        assert_eq!(serde_json::from_value::<ClientFrame>(v).unwrap(), f);
    }

    #[test]
    fn every_server_frame_names_its_channel() {
        let frames = [
            ServerFrame::Opened { id: 1 },
            ServerFrame::Output {
                id: 2,
                data: String::new(),
            },
            ServerFrame::Events {
                id: 3,
                events: Vec::new(),
            },
            ServerFrame::Closed {
                id: 4,
                reason: None,
            },
        ];
        for (i, f) in frames.iter().enumerate() {
            assert_eq!(f.id() as usize, i + 1, "{f:?}");
        }
    }

    #[test]
    fn a_channel_knows_which_session_it_is_about() {
        for c in [
            Channel::Terminal {
                session: "a".into(),
                tmux: None,
            },
            Channel::Events {
                session: "a".into(),
            },
            Channel::Status {
                session: "a".into(),
            },
            Channel::Chat {
                session: "a".into(),
                conv: "agent".into(),
                since: 0,
                fetch_pictures: false,
                deflate: false,
            },
        ] {
            assert_eq!(c.session(), "a");
        }
    }

    /// A port channel says which loopback it means, and one that does not
    /// means IPv4 -- what a dev server bound to `127.0.0.1` or `0.0.0.0` is on.
    #[test]
    fn a_port_channel_names_its_loopback() {
        let c = Channel::Port {
            session: "s".into(),
            port: 5173,
            host: Loopback::V6,
        };
        let v = serde_json::to_value(&c).unwrap();
        assert_eq!(v["kind"], "port");
        assert_eq!(v["host"], "v6");
        assert_eq!(serde_json::from_value::<Channel>(v).unwrap(), c);

        let bare: Channel =
            serde_json::from_str(r#"{"kind":"port","session":"s","port":3000}"#).unwrap();
        assert_eq!(
            bare,
            Channel::Port {
                session: "s".into(),
                port: 3000,
                host: Loopback::V4,
            }
        );
        assert_eq!(Loopback::V6.address(), "::1");
    }

    /// The reason terminal bytes are encoded at all: a PTY read can end in the
    /// middle of a multi-byte character, and that cannot go in a JSON string.
    #[test]
    fn arbitrary_bytes_survive_the_round_trip() {
        let cases: [&[u8]; 5] = [
            b"",
            b"hello",
            // A UTF-8 sequence cut in half, which is what a short read gives.
            &[0xe2, 0x8f],
            // Escapes, a NUL, and the top of the byte range.
            &[0x1b, b'[', b'3', b'1', b'm', 0x00, 0xff, 0xfe],
            &[0xf0, 0x9f, 0x92, 0xa9],
        ];
        for raw in cases {
            let encoded = bytes::encode(raw);
            assert!(
                encoded.is_ascii(),
                "the encoding has to be safe in a JSON string"
            );
            assert_eq!(bytes::decode(&encoded).as_deref(), Some(raw));
        }
    }

    #[test]
    fn something_that_is_not_base64_decodes_to_nothing_rather_than_panicking() {
        assert!(bytes::decode("not base64!!").is_none());
    }

    /// Input and output use the same encoding in both directions; a mismatch
    /// there is a terminal that echoes wrongly only for some characters.
    #[test]
    fn input_and_output_agree_about_the_encoding() {
        let typed = "ls -la\r".as_bytes();
        let sent = ClientFrame::Input {
            id: 1,
            data: bytes::encode(typed),
        };
        let json = serde_json::to_string(&sent).unwrap();
        let ClientFrame::Input { data, .. } = serde_json::from_str(&json).unwrap() else {
            panic!("not an input frame");
        };
        assert_eq!(bytes::decode(&data).as_deref(), Some(typed));

        let echoed = ServerFrame::Output {
            id: 1,
            data: bytes::encode(typed),
        };
        let json = serde_json::to_string(&echoed).unwrap();
        let ServerFrame::Output { data, .. } = serde_json::from_str(&json).unwrap() else {
            panic!("not an output frame");
        };
        assert_eq!(bytes::decode(&data).as_deref(), Some(typed));
    }

    /// A chat channel opened for the first time asks for everything, and says
    /// so by leaving `since` out.
    #[test]
    fn a_chat_channel_without_since_starts_from_the_beginning() {
        let c: Channel =
            serde_json::from_str(r#"{"kind":"chat","session":"s","conv":"chat-1"}"#).unwrap();
        assert_eq!(
            c,
            Channel::Chat {
                session: "s".into(),
                conv: "chat-1".into(),
                since: 0,
                fetch_pictures: false,
                deflate: false,
            }
        );
        // A client that fetches pictures says so, and one that does not is
        // written as it always was.
        let c: Channel = serde_json::from_str(
            r#"{"kind":"chat","session":"s","conv":"agent","since":4,"fetch_pictures":true,"deflate":true}"#,
        )
        .unwrap();
        assert!(matches!(
            c,
            Channel::Chat {
                fetch_pictures: true,
                deflate: true,
                since: 4,
                ..
            }
        ));
        let plain = Channel::Chat {
            session: "s".into(),
            conv: "agent".into(),
            since: 4,
            fetch_pictures: false,
            deflate: false,
        };
        assert_eq!(
            serde_json::to_value(&plain).unwrap(),
            serde_json::json!({"kind": "chat", "session": "s", "conv": "agent", "since": 4})
        );
        let f = ClientFrame::Chat {
            id: 2,
            command: ChatCommand::Send {
                text: "go".into(),
                files: vec![],
            },
        };
        let v = serde_json::to_value(&f).unwrap();
        assert_eq!(v["do"], "chat");
        assert_eq!(v["command"]["op"], "send");
        assert_eq!(serde_json::from_value::<ClientFrame>(v).unwrap(), f);
    }

    /// A client written before there were shells sends a terminal channel with
    /// no `tmux` in it at all. That has to keep meaning the agent's own, or
    /// upgrading the server would leave every one of them attaching to nothing.
    #[test]
    fn a_terminal_channel_without_a_tmux_name_still_parses() {
        let json = r#"{"kind":"terminal","session":"readme-fix"}"#;
        let c: Channel = serde_json::from_str(json).unwrap();
        assert_eq!(
            c,
            Channel::Terminal {
                session: "readme-fix".into(),
                tmux: None,
            }
        );
    }

    /// And a named one round-trips, so a second shell is a different channel
    /// rather than the same one twice.
    #[test]
    fn a_named_shell_is_a_different_channel_from_the_agent() {
        let agent = Channel::Terminal {
            session: "s".into(),
            tmux: None,
        };
        let shell = Channel::Terminal {
            session: "s".into(),
            tmux: Some("shell-1".into()),
        };
        assert_ne!(agent, shell);
        let back: Channel = serde_json::from_value(serde_json::to_value(&shell).unwrap()).unwrap();
        assert_eq!(back, shell);
    }
}
