//! Playback sync rules for a room. Pure logic: the session feeds it player
//! status and remote messages, and it answers with messages to send and commands
//! for the local player.

use serde::{Deserialize, Serialize};

pub const POLL_INTERVAL_MS: u64 = 250;
const SEEK_DEBOUNCE: f64 = 0.6;
const SUPPRESS_AFTER_APPLY: f64 = 1.5;
const PLAY_TOLERANCE: f64 = 1.0;
const RESYNC_TOLERANCE: f64 = 0.3;
const PAUSE_TOLERANCE: f64 = 0.15;
const MAX_AGE: f64 = 120.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlayState {
    Playing,
    Paused,
    Ad,
    Idle,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Status {
    pub state: PlayState,
    pub t: f64,
    pub length: f64,
}

/// Sent on the LiveKit data channel, topic [`TOPIC`]. The sender's identity
/// comes from LiveKit, so messages carry no `from` field.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Message {
    Sync {
        state: PlayState,
        t: f64,
        sent: f64,
        reason: String,
    },
    StateRequest {
        reason: String,
    },
    /// A web link for the room: just opened ("open"), or what the sender is
    /// watching, in answer to a newcomer ("current").
    Media {
        url: String,
        reason: String,
    },
    /// A newcomer asks what the room is watching.
    MediaRequest,
}

pub const TOPIC: &str = "sync";

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Command {
    Pause,
    Play,
    Seek(f64),
}

#[derive(Debug, Default)]
pub struct Syncer {
    last: Option<(Status, f64)>,
    pending_seek: Option<f64>,
    suppress_until: f64,
}

impl Syncer {
    /// Feed one local poll. `now` is a monotonic clock in seconds, `wall` is
    /// Unix time. Returns a message to broadcast, if the user did something.
    pub fn observe(&mut self, s: Status, now: f64, wall: f64) -> Option<Message> {
        let active = matches!(s.state, PlayState::Playing | PlayState::Paused);
        let (prev, prev_now) = self.last.replace((s, now))?;
        if now < self.suppress_until || !active {
            return None;
        }
        if prev.state == PlayState::Ad {
            // Our ad ended while the others kept watching: ask where they are.
            return Some(Message::StateRequest {
                reason: "catch-up".into(),
            });
        }
        if s.state != prev.state {
            self.pending_seek = None;
            let reason = if s.state == PlayState::Playing {
                "play"
            } else {
                "pause"
            };
            return Some(sync_message(s, wall, reason));
        }
        let elapsed = if s.state == PlayState::Playing {
            now - prev_now
        } else {
            0.0
        };
        // A backward jump, or forward faster than real time. A buffering stall
        // freezes time, which is not a seek.
        if s.t < prev.t - 1.0 || s.t > prev.t + elapsed + 2.0 {
            self.pending_seek = Some(now);
        } else if self
            .pending_seek
            .is_some_and(|at| now - at >= SEEK_DEBOUNCE)
        {
            self.pending_seek = None;
            return Some(sync_message(s, wall, "seek"));
        }
        None
    }

    /// Apply a remote message. Returns player commands, or None to ignore it.
    pub fn apply(&mut self, msg: &Message, local: Status, now: f64, wall: f64) -> Vec<Command> {
        let Message::Sync {
            state,
            t,
            sent,
            reason,
        } = msg
        else {
            return Vec::new();
        };
        let age = wall - sent;
        if age > MAX_AGE || !t.is_finite() {
            return Vec::new();
        }
        // The sender kept playing while the message travelled.
        let target = if *state == PlayState::Playing && age > 0.0 {
            t + age
        } else {
            *t
        };
        let mut commands = Vec::new();
        match (local.state, state) {
            (PlayState::Ad | PlayState::Idle, _) => return commands,
            (_, PlayState::Paused) => {
                if local.state != PlayState::Paused {
                    commands.push(Command::Pause);
                }
                if (local.t - target).abs() > PAUSE_TOLERANCE {
                    commands.push(Command::Seek(target));
                }
            }
            (_, PlayState::Playing) => {
                let tolerance = if reason == "play" || reason == "seek" {
                    PLAY_TOLERANCE
                } else {
                    RESYNC_TOLERANCE
                };
                if (local.t - target).abs() > tolerance {
                    commands.push(Command::Seek(target));
                }
                if local.state != PlayState::Playing {
                    commands.push(Command::Play);
                }
            }
            _ => return commands,
        }
        self.suppress_until = now + SUPPRESS_AFTER_APPLY;
        self.last = None;
        self.pending_seek = None;
        commands
    }

    /// The answer to a newcomer's or post-ad `state-request`.
    pub fn current(&self, s: Status, wall: f64) -> Option<Message> {
        matches!(s.state, PlayState::Playing | PlayState::Paused)
            .then(|| sync_message(s, wall, "welcome"))
    }
}

/// One activity line for a sync message, or `None` when it is not worth
/// showing. `who` is the sender's name, or `None` for this person.
pub fn describe(message: &Message, who: Option<&str>) -> Option<String> {
    let Message::Sync { t, reason, .. } = message else {
        return None;
    };
    let at = clock(*t);
    let line = match (reason.as_str(), who) {
        ("play", None) => format!("You played at {at}"),
        ("play", Some(name)) => format!("{name} played at {at}"),
        ("pause", None) => format!("You paused at {at}"),
        ("pause", Some(name)) => format!("{name} paused at {at}"),
        ("seek", None) => format!("You jumped to {at}"),
        ("seek", Some(name)) => format!("{name} jumped to {at}"),
        ("resync", None) => format!("You sent your position ({at})"),
        ("resync", Some(name)) => format!("{name} sent their position ({at})"),
        ("welcome", Some(name)) => format!("Caught up with {name} at {at}"),
        _ => return None,
    };
    Some(line)
}

/// A playback position as `M:SS`, or `H:MM:SS` from one hour on.
pub fn clock(seconds: f64) -> String {
    let total = seconds.max(0.0).round() as u64;
    let (h, m, s) = (total / 3600, total / 60 % 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

fn sync_message(s: Status, wall: f64, reason: &str) -> Message {
    Message::Sync {
        state: s.state,
        t: s.t,
        sent: wall,
        reason: reason.into(),
    }
}

/// In a group, only one person answers a `state-request`: whoever joined
/// earliest among everyone except the asker. `others` holds
/// `(identity, joined_at)` for remote participants.
pub fn should_answer(
    my_joined_at: i64,
    my_identity: &str,
    asker: &str,
    others: &[(String, i64)],
) -> bool {
    others
        .iter()
        .filter(|(identity, _)| identity != asker)
        .all(|(identity, joined)| (my_joined_at, my_identity) < (*joined, identity.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(state: PlayState, t: f64) -> Status {
        Status {
            state,
            t,
            length: 600.0,
        }
    }

    #[test]
    fn pause_and_seek_are_broadcast() {
        let mut s = Syncer::default();
        assert_eq!(s.observe(st(PlayState::Playing, 10.0), 0.0, 1000.0), None);
        let msg = s.observe(st(PlayState::Paused, 10.2), 0.25, 1000.25);
        assert!(
            matches!(msg, Some(Message::Sync { state: PlayState::Paused, ref reason, .. }) if reason == "pause")
        );
        // A jump is reported once scrubbing settles.
        assert_eq!(s.observe(st(PlayState::Paused, 90.0), 0.5, 1000.5), None);
        assert_eq!(s.observe(st(PlayState::Paused, 90.0), 0.75, 1000.75), None);
        let msg = s.observe(st(PlayState::Paused, 90.0), 1.2, 1001.2);
        assert!(
            matches!(msg, Some(Message::Sync { t, ref reason, .. }) if t == 90.0 && reason == "seek")
        );
    }

    #[test]
    fn remote_play_adds_travel_time_and_suppresses_echo() {
        let mut s = Syncer::default();
        let msg = Message::Sync {
            state: PlayState::Playing,
            t: 50.0,
            sent: 999.0,
            reason: "play".into(),
        };
        let commands = s.apply(&msg, st(PlayState::Paused, 20.0), 10.0, 1000.0);
        assert_eq!(commands, vec![Command::Seek(51.0), Command::Play]);
        // Our own player now changes; that must not bounce back to the group.
        assert_eq!(
            s.observe(st(PlayState::Playing, 51.0), 10.25, 1000.25),
            None
        );
        assert_eq!(s.observe(st(PlayState::Playing, 51.3), 10.5, 1000.5), None);
    }

    #[test]
    fn activity_lines() {
        let msg = |reason: &str, t: f64| Message::Sync {
            state: PlayState::Paused,
            t,
            sent: 0.0,
            reason: reason.into(),
        };
        assert_eq!(
            describe(&msg("pause", 3723.4), Some("Sam")).unwrap(),
            "Sam paused at 1:02:03"
        );
        assert_eq!(
            describe(&msg("seek", 65.0), None).unwrap(),
            "You jumped to 1:05"
        );
        assert_eq!(
            describe(&msg("play", 0.0), None).unwrap(),
            "You played at 0:00"
        );
        assert_eq!(describe(&msg("welcome", 9.0), None), None);
        assert_eq!(
            describe(
                &Message::StateRequest {
                    reason: "join".into()
                },
                Some("Sam")
            ),
            None
        );
    }

    #[test]
    fn ad_end_requests_state_instead_of_playing() {
        let mut s = Syncer::default();
        s.observe(st(PlayState::Ad, 0.0), 0.0, 1000.0);
        let msg = s.observe(st(PlayState::Playing, 40.0), 0.25, 1000.25);
        assert_eq!(
            msg,
            Some(Message::StateRequest {
                reason: "catch-up".into()
            })
        );
        let remote = Message::Sync {
            state: PlayState::Paused,
            t: 5.0,
            sent: 1000.0,
            reason: "pause".into(),
        };
        assert!(
            s.apply(&remote, st(PlayState::Ad, 0.0), 1.0, 1000.0)
                .is_empty()
        );
    }

    #[test]
    fn stale_messages_are_ignored() {
        let mut s = Syncer::default();
        let msg = Message::Sync {
            state: PlayState::Paused,
            t: 5.0,
            sent: 0.0,
            reason: "pause".into(),
        };
        assert!(
            s.apply(&msg, st(PlayState::Playing, 20.0), 1.0, 1000.0)
                .is_empty()
        );
    }

    #[test]
    fn only_the_earliest_member_answers() {
        let others = vec![("b".to_string(), 200), ("new".to_string(), 900)];
        assert!(should_answer(100, "a", "new", &others));
        assert!(!should_answer(300, "c", "new", &others));
        assert!(should_answer(300, "c", "new", &[("new".to_string(), 900)]));
    }

    #[test]
    fn wire_format_is_stable() {
        let msg = Message::Sync {
            state: PlayState::Playing,
            t: 1.5,
            sent: 2.0,
            reason: "seek".into(),
        };
        assert_eq!(
            serde_json::to_string(&msg).unwrap(),
            r#"{"type":"sync","state":"playing","t":1.5,"sent":2.0,"reason":"seek"}"#
        );
        let req: Message =
            serde_json::from_str(r#"{"type":"state-request","reason":"join"}"#).unwrap();
        assert_eq!(
            req,
            Message::StateRequest {
                reason: "join".into()
            }
        );
    }
}
