//! One joined room: LiveKit connection, microphone, member list and playback sync.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use livekit::prelude::*;
use livekit::{AudioProcessingOptions, PlatformAudio};
use serde::Serialize;
use tauri::{AppHandle, Emitter};
use thiserror::Error;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::task::JoinHandle;

use crate::links::ServerAddress;
use crate::net::{self, Api, NetError};
use crate::player::{self, Player, PlayerError};
use crate::sync::{self, Message, PlayState, Syncer};

#[derive(Debug, Error)]
pub enum SessionError {
    #[error(transparent)]
    Net(#[from] NetError),
    #[error(transparent)]
    Player(#[from] PlayerError),
    #[error("Could not connect to the room. {0}")]
    Room(String),
    #[error("Could not open the microphone. Check microphone permission in system settings.")]
    Microphone,
    #[error("The room is full.")]
    Full,
}

#[derive(Debug, Clone, Serialize)]
pub struct Member {
    pub id: String,
    pub name: String,
    pub local: bool,
    pub speaking: bool,
    pub muted: bool,
    pub muted_for_me: bool,
    /// "excellent", "good", "poor" or "lost".
    pub quality: &'static str,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Event {
    Members {
        members: Vec<Member>,
    },
    Connection {
        state: &'static str,
    },
    Playback {
        text: String,
        active: bool,
    },
    Activity {
        text: String,
    },
    /// Someone in the room is watching a link this person has not opened.
    Shared {
        url: String,
        by: String,
    },
    Ended {
        reason: String,
    },
}

#[derive(Default)]
struct Voice {
    muted: bool,
    deafened: bool,
    muted_before_deafen: bool,
    muted_for_me: HashSet<String>,
    speaking: HashSet<String>,
}

struct Playback {
    player: Player,
    syncer: Syncer,
    task: JoinHandle<()>,
    /// The web link being watched, if it can be shared with the room.
    shared: Option<String>,
    /// Whether any sync message has arrived since playback started; a
    /// newcomer who hears nothing asks again, open to anyone watching.
    heard: bool,
}

pub struct Session {
    pub address: ServerAddress,
    pub room_id: String,
    room: Arc<Room>,
    _audio: PlatformAudio,
    mic: LocalAudioTrack,
    voice: Mutex<Voice>,
    playback: tokio::sync::Mutex<Option<Playback>>,
    app: AppHandle,
    started: Instant,
    tasks: Mutex<Vec<JoinHandle<()>>>,
}

/// Seconds a newcomer waits for the room's position before asking anyone watching.
const RETRY_STATE_AFTER: f64 = 3.0;

fn wall() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or_default()
}

fn quality(q: ConnectionQuality) -> &'static str {
    match q {
        ConnectionQuality::Excellent => "excellent",
        ConnectionQuality::Good => "good",
        ConnectionQuality::Poor => "poor",
        ConnectionQuality::Lost => "lost",
    }
}

pub fn processing(noise: bool) -> AudioProcessingOptions {
    AudioProcessingOptions {
        echo_cancellation: true,
        noise_suppression: noise,
        auto_gain_control: true,
        prefer_hardware_processing: true,
    }
}

impl Session {
    pub async fn join(
        app: AppHandle,
        address: ServerAddress,
        room_id: String,
        name: &str,
        audio: PlatformAudio,
    ) -> Result<Arc<Self>, SessionError> {
        let token = Api::new(&address)?.join(&room_id, name).await?;
        let mut tunnel = None;
        let url = if address.fingerprint.is_some() {
            let (url, task) = net::pinned_tunnel(&address).await?;
            tunnel = Some(task);
            url
        } else {
            format!("wss://{}", address.host)
        };

        let mic = LocalAudioTrack::create_audio_track("microphone", audio.rtc_source());
        let publish = TrackPublishOptions {
            source: TrackSource::Microphone,
            dtx: true,
            red: true,
            ..Default::default()
        };
        let mut options = RoomOptions::default();
        options.auto_subscribe = true;
        options.publish_tracks = vec![(LocalTrack::Audio(mic.clone()), publish)];
        let (room, events) = Room::connect(&url, &token, options)
            .await
            .map_err(|e| match e {
                RoomError::Request { message, .. } if message.contains("full") => {
                    SessionError::Full
                }
                other => SessionError::Room(other.to_string()),
            })?;
        audio
            .start_recording()
            .map_err(|_| SessionError::Microphone)?;

        let session = Arc::new(Self {
            address,
            room_id,
            room: Arc::new(room),
            _audio: audio,
            mic,
            voice: Mutex::new(Voice::default()),
            playback: tokio::sync::Mutex::new(None),
            app,
            started: Instant::now(),
            tasks: Mutex::new(tunnel.into_iter().collect()),
        });
        let events_task = tokio::spawn(session.clone().handle_events(events));
        session.tasks.lock().expect("tasks").push(events_task);
        session.emit(Event::Connection { state: "connected" });
        session.emit_members();
        Ok(session)
    }

    fn emit(&self, event: Event) {
        let _ = self.app.emit("session", event);
    }

    fn now(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    pub fn members(&self) -> Vec<Member> {
        let voice = self.voice.lock().expect("voice");
        let local = self.room.local_participant();
        let mut members = vec![Member {
            id: local.identity().to_string(),
            name: local.name(),
            local: true,
            speaking: voice.speaking.contains(local.identity().as_str()) && !voice.muted,
            muted: voice.muted,
            muted_for_me: false,
            quality: quality(local.connection_quality()),
        }];
        let mut remote: Vec<_> = self.room.remote_participants().into_values().collect();
        remote.sort_by_key(|p| p.joined_at());
        for p in remote {
            let id = p.identity().to_string();
            let muted = p
                .track_publications()
                .values()
                .filter(|t| t.source() == TrackSource::Microphone)
                .all(|t| t.is_muted());
            members.push(Member {
                speaking: voice.speaking.contains(&id) && !muted,
                muted_for_me: voice.muted_for_me.contains(&id),
                name: p.name(),
                local: false,
                muted,
                quality: quality(p.connection_quality()),
                id,
            });
        }
        members
    }

    fn emit_members(&self) {
        self.emit(Event::Members {
            members: self.members(),
        });
    }

    /// Turns remote voices on or off to match Deafen and "Mute for me".
    fn apply_listening(&self) {
        let voice = self.voice.lock().expect("voice");
        for p in self.room.remote_participants().into_values() {
            let silenced = voice.deafened || voice.muted_for_me.contains(p.identity().as_str());
            for publication in p.track_publications().into_values() {
                if let Some(RemoteTrack::Audio(track)) = publication.track() {
                    if silenced {
                        track.disable()
                    } else {
                        track.enable()
                    }
                }
            }
        }
    }

    pub fn set_muted(&self, muted: bool) {
        {
            let mut voice = self.voice.lock().expect("voice");
            voice.muted = muted;
            // Unmuting while deafened also undeafens, as in Discord.
            if !muted && voice.deafened {
                voice.deafened = false;
            }
        }
        if muted {
            self.mic.mute()
        } else {
            self.mic.unmute()
        }
        self.apply_listening();
        self.emit_members();
    }

    pub fn set_deafened(&self, deafened: bool) {
        let mute = {
            let mut voice = self.voice.lock().expect("voice");
            if deafened == voice.deafened {
                return;
            }
            voice.deafened = deafened;
            if deafened {
                voice.muted_before_deafen = voice.muted;
                voice.muted = true;
            } else {
                voice.muted = voice.muted_before_deafen;
            }
            voice.muted
        };
        if mute {
            self.mic.mute()
        } else {
            self.mic.unmute()
        }
        self.apply_listening();
        self.emit_members();
    }

    pub fn voice_state(&self) -> (bool, bool) {
        let voice = self.voice.lock().expect("voice");
        (voice.muted, voice.deafened)
    }

    pub fn set_muted_for_me(&self, id: &str, muted: bool) {
        {
            let mut voice = self.voice.lock().expect("voice");
            if muted {
                voice.muted_for_me.insert(id.to_owned())
            } else {
                voice.muted_for_me.remove(id)
            };
        }
        self.apply_listening();
        self.emit_members();
    }

    pub async fn leave(&self) {
        if let Some(playback) = self.playback.lock().await.take() {
            playback.task.abort();
        }
        let _ = self.room.close().await;
        for task in self.tasks.lock().expect("tasks").drain(..) {
            task.abort();
        }
    }
}

impl Session {
    async fn handle_events(self: Arc<Self>, mut events: UnboundedReceiver<RoomEvent>) {
        while let Some(event) = events.recv().await {
            match event {
                RoomEvent::ParticipantConnected(p) => {
                    self.emit(Event::Activity {
                        text: format!("{} joined", p.name()),
                    });
                    self.emit_members();
                }
                RoomEvent::ParticipantDisconnected(p) => {
                    self.voice
                        .lock()
                        .expect("voice")
                        .speaking
                        .remove(p.identity().as_str());
                    self.emit(Event::Activity {
                        text: format!("{} left", p.name()),
                    });
                    self.emit_members();
                }
                RoomEvent::TrackSubscribed { .. } => {
                    self.apply_listening();
                    self.emit_members();
                }
                RoomEvent::TrackMuted { .. }
                | RoomEvent::TrackUnmuted { .. }
                | RoomEvent::TrackUnpublished { .. }
                | RoomEvent::ConnectionQualityChanged { .. }
                | RoomEvent::ParticipantNameChanged { .. } => self.emit_members(),
                RoomEvent::ActiveSpeakersChanged { speakers } => {
                    self.voice.lock().expect("voice").speaking =
                        speakers.iter().map(|p| p.identity().to_string()).collect();
                    self.emit_members();
                }
                RoomEvent::DataReceived {
                    payload,
                    topic,
                    participant: Some(sender),
                    ..
                } if topic.as_deref() == Some(sync::TOPIC) => {
                    match serde_json::from_slice::<Message>(&payload) {
                        Ok(message @ (Message::Media { .. } | Message::MediaRequest)) => {
                            self.on_media(message, &sender).await;
                        }
                        Ok(message) => self.on_sync(message, &sender).await,
                        Err(_) => {}
                    }
                }
                RoomEvent::Reconnecting => self.emit(Event::Connection {
                    state: "reconnecting",
                }),
                RoomEvent::Reconnected => self.emit(Event::Connection { state: "connected" }),
                RoomEvent::Disconnected { reason } => {
                    self.emit(Event::Ended {
                        reason: format!("{reason:?}"),
                    });
                    break;
                }
                _ => {}
            }
        }
    }

    async fn send(&self, message: &Message) {
        let Ok(payload) = serde_json::to_vec(message) else {
            return;
        };
        let packet = DataPacket {
            payload,
            topic: Some(sync::TOPIC.into()),
            reliable: true,
            ..Default::default()
        };
        if self
            .room
            .local_participant()
            .publish_data(packet)
            .await
            .is_err()
        {
            self.emit(Event::Activity {
                text: "Could not send a sync update".into(),
            });
        } else if let Some(text) = sync::describe(message, None) {
            self.emit(Event::Activity { text });
        }
    }

    async fn on_sync(&self, message: Message, sender: &RemoteParticipant) {
        let mut playback = self.playback.lock().await;
        let Some(playback) = playback.as_mut() else {
            return;
        };
        let Ok(local) = playback.player.status().await else {
            return;
        };
        match &message {
            // "any": the newcomer heard nothing (the earliest member may not
            // be watching), so everyone watching answers.
            Message::StateRequest { reason } if reason == "any" => {
                if let Some(reply) = playback.syncer.current(local, wall()) {
                    self.send(&reply).await;
                }
            }
            Message::StateRequest { .. } => {
                let me = self.room.local_participant();
                let others: Vec<(String, i64)> = self
                    .room
                    .remote_participants()
                    .into_values()
                    .map(|p| (p.identity().to_string(), p.joined_at()))
                    .collect();
                if sync::should_answer(
                    me.joined_at(),
                    me.identity().as_str(),
                    sender.identity().as_str(),
                    &others,
                ) && let Some(reply) = playback.syncer.current(local, wall())
                {
                    self.send(&reply).await;
                }
            }
            Message::Media { .. } | Message::MediaRequest => {}
            Message::Sync { .. } => {
                playback.heard = true;
                let commands = playback.syncer.apply(&message, local, self.now(), wall());
                // A welcome reply only matters to whoever it moved.
                let welcome =
                    matches!(&message, Message::Sync { reason, .. } if reason == "welcome");
                if (!welcome || !commands.is_empty())
                    && let Some(text) = sync::describe(&message, Some(&sender.name()))
                {
                    self.emit(Event::Activity { text });
                }
                for command in commands {
                    let _ = playback.player.run(command, local.length).await;
                }
            }
        }
    }

    /// Shared links: answers newcomers, opens links others open, and tells the
    /// UI about links being watched that this person has not opened yet.
    async fn on_media(self: &Arc<Self>, message: Message, sender: &RemoteParticipant) {
        let watching = self
            .playback
            .lock()
            .await
            .as_ref()
            .and_then(|p| p.shared.clone());
        match message {
            Message::MediaRequest => {
                if let Some(url) = watching {
                    self.send(&Message::Media {
                        url,
                        reason: "current".into(),
                    })
                    .await;
                }
            }
            Message::Media { url, reason } => {
                // Links from others get the same check as our own.
                let Some(url) = player::shareable(&url) else {
                    return;
                };
                if watching.as_deref() == Some(url.as_str()) {
                    return;
                }
                let by = sender.name();
                if reason == "open" {
                    self.emit(Event::Activity {
                        text: format!("{by} opened a video. Opening it here too."),
                    });
                    let session = self.clone();
                    tokio::spawn(async move {
                        if let Err(error) = session.start_playback(&url, false).await {
                            session.emit(Event::Activity {
                                text: format!("Could not open it here: {error}"),
                            });
                        }
                    });
                } else {
                    self.emit(Event::Shared { url, by });
                }
            }
            _ => {}
        }
    }

    /// Asks the room what it is watching; called once after joining.
    pub async fn ask_for_media(&self) {
        self.send(&Message::MediaRequest).await;
    }

    /// Opens the media (VLC, or a YouTube tab) and starts syncing it. With
    /// `announce`, a web link is also opened for everyone in the room.
    pub async fn start_playback(
        self: &Arc<Self>,
        media: &str,
        announce: bool,
    ) -> Result<(), SessionError> {
        self.stop_playback().await;
        let shared = player::shareable(media);
        let player = if player::is_youtube(media) {
            let bridge = player::browser::BrowserBridge::start().await?;
            tauri_plugin_opener::open_url(media.trim(), None::<&str>)
                .map_err(|_| PlayerError::NoTab)?;
            Player::Browser(bridge)
        } else {
            let vlc = player::vlc::find_vlc().ok_or(PlayerError::VlcMissing)?;
            Player::Vlc(Box::new(player::vlc::Vlc::open(vlc, media.trim()).await?))
        };
        let task = tokio::spawn(self.clone().watch());
        *self.playback.lock().await = Some(Playback {
            player,
            syncer: Syncer::default(),
            task,
            shared: shared.clone(),
            heard: false,
        });
        self.emit(Event::Playback {
            text: "Opening…".into(),
            active: true,
        });
        if announce && let Some(url) = shared {
            self.send(&Message::Media {
                url,
                reason: "open".into(),
            })
            .await;
            self.emit(Event::Activity {
                text: "You opened a video for everyone".into(),
            });
        }
        Ok(())
    }

    pub async fn stop_playback(&self) {
        if let Some(playback) = self.playback.lock().await.take() {
            playback.task.abort();
        }
        self.emit(Event::Playback {
            text: "Nothing playing".into(),
            active: false,
        });
    }

    /// Sends our position to everyone.
    pub async fn push_position(&self) {
        let message = {
            let mut guard = self.playback.lock().await;
            let Some(playback) = guard.as_mut() else {
                return;
            };
            let Ok(status) = playback.player.status().await else {
                return;
            };
            playback.syncer.current(status, wall())
        };
        if let Some(Message::Sync {
            state,
            t,
            sent,
            rate,
            ..
        }) = message
        {
            self.send(&Message::Sync {
                state,
                t,
                sent,
                reason: "resync".into(),
                rate,
            })
            .await;
        }
    }

    async fn watch(self: Arc<Self>) {
        let mut ticker =
            tokio::time::interval(std::time::Duration::from_millis(sync::POLL_INTERVAL_MS));
        // When we asked the room for its position, and whether we asked again.
        let mut ready: Option<f64> = None;
        let mut retried = false;
        let mut last_text = String::new();
        loop {
            ticker.tick().await;
            let (outgoing, text, closed) = {
                let mut guard = self.playback.lock().await;
                let Some(playback) = guard.as_mut() else {
                    return;
                };
                if playback.player.closed() {
                    (None, String::new(), true)
                } else {
                    match playback.player.status().await {
                        Ok(status) => {
                            let mut out = playback.syncer.observe(status, self.now(), wall());
                            let active =
                                matches!(status.state, PlayState::Playing | PlayState::Paused);
                            if active && ready.is_none() {
                                ready = Some(self.now());
                                // Newcomer: ask the group where they are.
                                out = Some(Message::StateRequest {
                                    reason: "join".into(),
                                });
                            } else if let Some(asked) = ready.filter(|_| !retried)
                                && !playback.heard
                                && self.now() - asked > RETRY_STATE_AFTER
                            {
                                retried = true;
                                out = Some(Message::StateRequest {
                                    reason: "any".into(),
                                });
                            }
                            let text = match status.state {
                                PlayState::Playing => "Playing in sync".to_owned(),
                                PlayState::Paused => "Paused in sync".to_owned(),
                                PlayState::Ad => "Ad playing; will catch up after it".to_owned(),
                                PlayState::Idle => {
                                    "Open the video in the player to start".to_owned()
                                }
                            };
                            (out, text, false)
                        }
                        Err(error) => (None, error.to_string(), false),
                    }
                }
            };
            if closed {
                self.playback.lock().await.take();
                self.emit(Event::Playback {
                    text: "Player closed".into(),
                    active: false,
                });
                return;
            }
            if text != last_text {
                self.emit(Event::Playback {
                    text: text.clone(),
                    active: true,
                });
                last_text = text;
            }
            if let Some(message) = outgoing {
                self.send(&message).await;
            }
        }
    }
}
