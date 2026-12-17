//! State of one connection, and the reconnect delay. Pure: time is passed in.

use std::time::Duration;

use crate::protocol::{self, Message, Refused};

pub const SILENCE_LIMIT: Duration = Duration::from_secs(60);

#[derive(Debug, PartialEq)]
pub enum Action {
    Send(Message),
    /// The Central said welcome.
    Connected,
    /// Send what the PC is using.
    Report,
    /// Drop this connection and reconnect.
    Close(String),
    /// Stop the program.
    Fatal(String),
}

pub struct Session {
    last_heard: Duration,
    heartbeat: Option<Duration>,
    next_ping: Duration,
    ping_id: u64,
}

impl Session {
    pub fn new(now: Duration) -> Self {
        Session {
            last_heard: now,
            heartbeat: None,
            next_ping: now,
            ping_id: 0,
        }
    }

    /// Anything at all arrived from the Central.
    pub fn heard(&mut self, now: Duration) {
        self.last_heard = now;
    }

    pub fn on_text(&mut self, text: &str, now: Duration) -> Vec<Action> {
        self.heard(now);
        match protocol::decode(text) {
            Ok(Message::Welcome { heartbeat_seconds }) if self.heartbeat.is_none() => {
                let every = Duration::from_secs(heartbeat_seconds.max(1));
                self.heartbeat = Some(every);
                self.next_ping = now.saturating_add(every);
                vec![Action::Connected, Action::Report]
            }
            Ok(Message::Ping { id }) => vec![Action::Send(Message::Pong { id })],
            Ok(Message::Error { reason }) => match reason.as_str() {
                "unsupported_version" => vec![Action::Fatal(
                    "the Central does not support this protocol version; update alx".into(),
                )],
                "unknown_type" => vec![],
                other => vec![Action::Close(format!(
                    "the Central reported {}",
                    other.escape_default()
                ))],
            },
            Ok(_) => vec![],
            Err(refused) => {
                let reason = refused.reason().to_string();
                let mut actions = vec![Action::Send(Message::Error {
                    reason: reason.clone(),
                })];
                if refused != Refused::UnknownType {
                    actions.push(Action::Close(format!("refused a message: {reason}")));
                }
                actions
            }
        }
    }

    pub fn tick(&mut self, now: Duration) -> Vec<Action> {
        if now.saturating_sub(self.last_heard) >= SILENCE_LIMIT {
            return vec![Action::Close("no message for 60 s".into())];
        }
        match self.heartbeat {
            Some(every) if now >= self.next_ping => {
                self.next_ping = now.saturating_add(every);
                self.ping_id += 1;
                let ping = Message::Ping {
                    id: self.ping_id.into(),
                };
                vec![Action::Send(ping), Action::Report]
            }
            _ => vec![],
        }
    }
}

/// Delay before reconnection number `failures` (from 0): 1, 2, 4, 8, 16, 30, 30...
pub fn backoff(failures: u32) -> Duration {
    Duration::from_secs((1u64 << failures.min(5)).min(30))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    const WELCOME: &str = r#"{"v":1,"type":"welcome","heartbeat_seconds":20}"#;

    #[test]
    fn pings_every_heartbeat_only_after_welcome() {
        let mut s = Session::new(at(0));
        assert_eq!(s.tick(at(30)), vec![]);
        let welcomed = vec![Action::Connected, Action::Report];
        assert_eq!(s.on_text(WELCOME, at(30)), welcomed);
        assert_eq!(s.tick(at(49)), vec![]);
        let ping = |id: u64| {
            let ping = Message::Ping { id: id.into() };
            vec![Action::Send(ping), Action::Report]
        };
        assert_eq!(s.tick(at(50)), ping(1));
        assert_eq!(s.tick(at(51)), vec![]);
        assert_eq!(s.tick(at(70)), ping(2));
    }

    #[test]
    fn answers_ping_with_the_same_id() {
        let actions = Session::new(at(0)).on_text(r#"{"v":1,"type":"ping","id":7}"#, at(1));
        assert_eq!(actions, vec![Action::Send(Message::Pong { id: 7.into() })]);
    }

    #[test]
    fn drops_after_60_s_of_silence() {
        let mut s = Session::new(at(0));
        assert_eq!(s.tick(at(59)), vec![]);
        assert!(matches!(s.tick(at(60))[..], [Action::Close(_)]));
        s.heard(at(100));
        assert_eq!(s.tick(at(159)), vec![]);
        assert!(matches!(s.tick(at(160))[..], [Action::Close(_)]));
    }

    #[test]
    fn errors_are_never_answered() {
        for v in [1, 2] {
            let text = format!(r#"{{"v":{v},"type":"error","reason":"unsupported_version"}}"#);
            let actions = Session::new(at(0)).on_text(&text, at(0));
            assert!(matches!(actions[..], [Action::Fatal(_)]));
        }
        let many = r#"{"v":1,"type":"error","reason":"too_many_nodes"}"#;
        let actions = Session::new(at(0)).on_text(many, at(0));
        assert!(matches!(actions[..], [Action::Close(_)]));
    }

    #[test]
    fn unknown_type_keeps_the_connection() {
        let actions = Session::new(at(0)).on_text(r#"{"v":1,"type":"x"}"#, at(0));
        assert!(matches!(actions[..], [Action::Send(_)]));
        let actions = Session::new(at(0)).on_text("junk", at(0));
        assert!(matches!(actions[..], [Action::Send(_), Action::Close(_)]));
    }

    #[test]
    fn backoff_doubles_up_to_30_s() {
        let seconds: Vec<u64> = (0..8).map(|n| backoff(n).as_secs()).collect();
        assert_eq!(seconds, [1, 2, 4, 8, 16, 30, 30, 30]);
        assert_eq!(backoff(u32::MAX), at(30));
    }
}
