//! Tauri commands called from the UI. Errors are user-facing sentences.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tauri::{AppHandle, State};

use crate::AppState;
use crate::links::{self, Link, ServerAddress};
use crate::net::{Api, NetError};
use crate::session::{Member, Session, SessionError};
use crate::settings::{SavedServer, Settings};

type Result<T> = std::result::Result<T, String>;

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

fn update_settings<T>(
    state: &AppState,
    change: impl FnOnce(&mut Settings) -> T,
) -> Result<(T, Settings)> {
    let mut settings = state.settings.lock().map_err(text)?;
    let mut updated = settings.clone();
    let value = change(&mut updated);
    updated
        .save(&state.settings_path)
        .map_err(|_| "Could not save your settings.".to_owned())?;
    *settings = updated.clone();
    Ok((value, updated))
}

fn saved_address(state: &AppState, host: &str) -> Result<ServerAddress> {
    let settings = state.settings.lock().map_err(text)?;
    settings
        .servers
        .iter()
        .find(|s| s.address.key() == host.to_ascii_lowercase())
        .map(|s| s.address.clone())
        .ok_or_else(|| "Add this server first.".to_owned())
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Result<Settings> {
    Ok(state.settings.lock().map_err(text)?.clone())
}

/// Collapses whitespace and caps the length of a display name.
fn clean_name(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(48)
        .collect()
}

#[tauri::command]
pub fn set_name(state: State<'_, AppState>, name: String) -> Result<Settings> {
    let name = clean_name(&name);
    Ok(update_settings(&state, |s| s.name = name)?.1)
}

/// Links the app was launched with (cold start from a couchline:// link).
#[tauri::command]
pub fn pending_links(app: AppHandle) -> Vec<String> {
    use tauri_plugin_deep_link::DeepLinkExt;
    app.deep_link()
        .get_current()
        .ok()
        .flatten()
        .unwrap_or_default()
        .into_iter()
        .map(|u| u.to_string())
        .collect()
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ParsedLink {
    Server { host: String },
    Join { host: String, room: String },
}

/// Saves the server if needed and tells the UI what the link points to.
#[tauri::command]
pub async fn parse_link(state: State<'_, AppState>, link: String) -> Result<ParsedLink> {
    match links::parse(&link).map_err(text)? {
        Link::Server { address, name } => {
            let host = address.host.clone();
            add_address(&state, address, name).await?;
            Ok(ParsedLink::Server { host })
        }
        Link::Join { address, room } => {
            let host = address.host.clone();
            let known = state
                .settings
                .lock()
                .map_err(text)?
                .servers
                .iter()
                .any(|s| s.address == address);
            if !known {
                add_address(&state, address, None).await?;
            }
            Ok(ParsedLink::Join { host, room })
        }
    }
}

async fn add_address(
    state: &AppState,
    address: ServerAddress,
    name: Option<String>,
) -> Result<Settings> {
    let info = Api::new(&address)
        .map_err(text)?
        .info()
        .await
        .map_err(text)?;
    let name = name
        .filter(|n| !n.trim().is_empty())
        .unwrap_or(if info.name.is_empty() {
            links::host_only(&address.host).to_owned()
        } else {
            info.name
        });
    Ok(update_settings(state, |s| s.upsert_server(SavedServer { address, name }))?.1)
}

/// Adds a server from a link or a typed address after checking it answers.
#[tauri::command]
pub async fn add_server(state: State<'_, AppState>, link: String) -> Result<Settings> {
    match links::parse(&link).map_err(text)? {
        Link::Server { address, name } => add_address(&state, address, name).await,
        Link::Join { address, .. } => add_address(&state, address, None).await,
    }
}

/// The link to give friends so they can add this server.
#[tauri::command]
pub fn share_server(state: State<'_, AppState>, host: String) -> Result<String> {
    let settings = state.settings.lock().map_err(text)?;
    let server = settings
        .servers
        .iter()
        .find(|s| s.address.key() == host.to_ascii_lowercase())
        .ok_or_else(|| "Add this server first.".to_owned())?;
    Ok(links::server_link(&server.address, Some(&server.name)))
}

/// Renames a saved server, or points it at a new address or server link.
/// A new address is checked before it is saved.
#[tauri::command]
pub async fn update_server(
    state: State<'_, AppState>,
    host: String,
    name: String,
    address: String,
) -> Result<Settings> {
    let current = saved_address(&state, &host)?;
    let name = clean_name(&name);
    if name.is_empty() {
        return Err("Give the server a name.".into());
    }
    let typed = address.trim();
    let address = if typed.is_empty() || typed.eq_ignore_ascii_case(&current.host) {
        current.clone()
    } else {
        let parsed = match links::parse(typed).map_err(text)? {
            Link::Server { address, .. } | Link::Join { address, .. } => address,
        };
        if typed.contains("://") || current.fingerprint.is_none() {
            check_server(&parsed).await?;
            parsed
        } else {
            // A bare new address for a self-signed server: it is usually the
            // same server under a new IP, so try its pinned certificate first,
            // then a normal certificate (for example after adding a domain).
            let pinned = ServerAddress {
                fingerprint: current.fingerprint.clone(),
                ..parsed.clone()
            };
            if check_server(&pinned).await.is_ok() {
                pinned
            } else {
                check_server(&parsed).await.map_err(|error| {
                    format!("{error} If the server gave you a new link, paste that instead.")
                })?;
                parsed
            }
        }
    };
    let server = SavedServer { address, name };
    let (found, settings) = update_settings(&state, |s| s.replace_server(&host, server))?;
    if !found {
        return Err("Add this server first.".into());
    }
    Ok(settings)
}

async fn check_server(address: &ServerAddress) -> Result<()> {
    Api::new(address)
        .map_err(text)?
        .info()
        .await
        .map_err(text)?;
    Ok(())
}

#[tauri::command]
pub fn remove_server(state: State<'_, AppState>, host: String) -> Result<Settings> {
    Ok(update_settings(&state, |s| s.remove_server(&host))?.1)
}

#[tauri::command]
pub async fn create_room(state: State<'_, AppState>, host: String) -> Result<String> {
    let address = saved_address(&state, &host)?;
    Api::new(&address)
        .map_err(text)?
        .create_room()
        .await
        .map_err(text)
}

#[derive(Serialize)]
pub struct RoomState {
    host: String,
    server_name: String,
    room: String,
    invite: String,
    members: Vec<Member>,
    muted: bool,
    deafened: bool,
}

fn room_state_of(state: &AppState, session: &Session) -> RoomState {
    let server_name = state
        .settings
        .lock()
        .ok()
        .and_then(|s| {
            s.servers
                .iter()
                .find(|x| x.address == session.address)
                .map(|x| x.name.clone())
        })
        .unwrap_or_default();
    let (muted, deafened) = session.voice_state();
    RoomState {
        host: session.address.host.clone(),
        server_name,
        room: session.room_id.clone(),
        invite: links::invite_link(&session.address, &session.room_id),
        members: session.members(),
        muted,
        deafened,
    }
}

fn platform_audio(state: &AppState) -> Result<livekit::PlatformAudio> {
    let mut audio = state.audio.lock().map_err(text)?;
    if let Some(audio) = audio.as_ref() {
        return Ok(audio.clone());
    }
    let created = livekit::PlatformAudio::new()
        .map_err(|_| "Could not open the audio devices.".to_owned())?;
    let settings = state.settings.lock().map_err(text)?.clone();
    if let Some(id) = &settings.input_device {
        let _ = created.set_recording_device(&livekit::RecordingDeviceId::from_unchecked_guid(id));
    }
    if let Some(id) = &settings.output_device {
        let _ = created.set_playout_device(&livekit::PlayoutDeviceId::from_unchecked_guid(id));
    }
    let _ =
        created.configure_audio_processing(crate::session::processing(settings.noise_suppression));
    *audio = Some(created.clone());
    Ok(created)
}

#[tauri::command]
pub async fn join_room(
    app: AppHandle,
    state: State<'_, AppState>,
    host: String,
    room: String,
) -> Result<RoomState> {
    if !links::valid_room(&room) {
        return Err("This invite is damaged. Ask for a new one.".into());
    }
    let address = saved_address(&state, &host)?;
    let name = {
        let name = state.settings.lock().map_err(text)?.name.clone();
        if name.is_empty() {
            "Guest".to_owned()
        } else {
            name
        }
    };
    let mut current = state.session.lock().await;
    if let Some(old) = current.take() {
        old.leave().await;
    }
    let audio = platform_audio(&state)?;
    let session = match Session::join(app, address.clone(), room.clone(), &name, audio).await {
        Ok(session) => session,
        Err(error @ SessionError::Net(NetError::RoomMissing)) => {
            update_settings(&state, |s| s.forget_room(&address.host, &room))?;
            return Err(text(error));
        }
        Err(error) => return Err(text(error)),
    };
    if let Err(error) = update_settings(&state, |s| s.touch_room(&address.host, &room, unix_now()))
    {
        session.leave().await;
        return Err(error);
    }
    let snapshot = room_state_of(&state, &session);
    *current = Some(session);
    Ok(snapshot)
}

async fn current(state: &AppState) -> Result<Arc<Session>> {
    state
        .session
        .lock()
        .await
        .clone()
        .ok_or_else(|| "You are not in a room.".to_owned())
}

#[tauri::command]
pub async fn room_state(state: State<'_, AppState>) -> Result<Option<RoomState>> {
    Ok(state
        .session
        .lock()
        .await
        .as_ref()
        .map(|s| room_state_of(&state, s)))
}

#[tauri::command]
pub async fn leave_room(state: State<'_, AppState>) -> Result<()> {
    if let Some(session) = state.session.lock().await.take() {
        session.leave().await;
    }
    Ok(())
}

#[tauri::command]
pub async fn set_muted(state: State<'_, AppState>, muted: bool) -> Result<()> {
    current(&state).await?.set_muted(muted);
    Ok(())
}

#[tauri::command]
pub async fn set_deafened(state: State<'_, AppState>, deafened: bool) -> Result<()> {
    current(&state).await?.set_deafened(deafened);
    Ok(())
}

#[tauri::command]
pub async fn set_muted_for_me(state: State<'_, AppState>, id: String, muted: bool) -> Result<()> {
    current(&state).await?.set_muted_for_me(&id, muted);
    Ok(())
}

#[tauri::command]
pub async fn start_playback(state: State<'_, AppState>, media: String) -> Result<()> {
    let media = media.trim();
    if media.is_empty() {
        return Err("Paste a link or choose a file.".into());
    }
    current(&state)
        .await?
        .start_playback(media, true)
        .await
        .map_err(text)
}

/// Asks the room what it is watching. The UI calls this once it listens for
/// session events, so the answer ("shared") is not missed.
#[tauri::command]
pub async fn ask_for_media(state: State<'_, AppState>) -> Result<()> {
    current(&state).await?.ask_for_media().await;
    Ok(())
}

#[tauri::command]
pub async fn stop_playback(state: State<'_, AppState>) -> Result<()> {
    current(&state).await?.stop_playback().await;
    Ok(())
}

#[tauri::command]
pub async fn push_position(state: State<'_, AppState>) -> Result<()> {
    current(&state).await?.push_position().await;
    Ok(())
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Device {
    id: String,
    name: String,
}

#[derive(Serialize)]
pub struct DeviceList {
    devices: Vec<Device>,
    /// The device the system default currently points at, when known.
    default_name: Option<String>,
}

#[derive(Serialize)]
pub struct Devices {
    inputs: DeviceList,
    outputs: DeviceList,
    input: Option<String>,
    output: Option<String>,
    noise_suppression: bool,
}

/// Operating systems list their default device a second time under an alias
/// ("default (MacBook Air Microphone)", "Default - Speakers (Realtek)"). The UI
/// already offers "System default", so drop the alias and remember the real
/// name it points at. A selected alias stays listed so the choice still shows.
fn fold_default(devices: Vec<Device>, selected: Option<&str>) -> DeviceList {
    let mut default_name = None;
    let mut kept = Vec::with_capacity(devices.len());
    for device in devices {
        let lower = device.name.to_lowercase();
        let target = if let Some(rest) = lower.strip_prefix("default (") {
            rest.strip_suffix(')')
                .map(|_| &device.name["default (".len()..device.name.len() - 1])
        } else if lower.starts_with("default - ") || lower.starts_with("communication - ") {
            device.name.split_once(" - ").map(|(_, name)| name)
        } else if lower == "default" {
            Some("")
        } else {
            None
        };
        match target {
            Some(name) if selected != Some(device.id.as_str()) => {
                if default_name.is_none() && !lower.starts_with("communication") && !name.is_empty()
                {
                    default_name = Some(name.to_owned());
                }
            }
            _ => kept.push(device),
        }
    }
    DeviceList {
        devices: kept,
        default_name,
    }
}

#[tauri::command]
pub fn audio_devices(state: State<'_, AppState>) -> Result<Devices> {
    let audio = platform_audio(&state)?;
    let settings = state.settings.lock().map_err(text)?;
    let listed = |devices: Vec<Device>, selected: &Option<String>| {
        fold_default(devices, selected.as_deref())
    };
    Ok(Devices {
        inputs: listed(
            audio
                .recording_devices()
                .map(|d| Device {
                    id: d.id.as_str().to_owned(),
                    name: d.name,
                })
                .collect(),
            &settings.input_device,
        ),
        outputs: listed(
            audio
                .playout_devices()
                .map(|d| Device {
                    id: d.id.as_str().to_owned(),
                    name: d.name,
                })
                .collect(),
            &settings.output_device,
        ),
        input: settings.input_device.clone(),
        output: settings.output_device.clone(),
        noise_suppression: settings.noise_suppression,
    })
}

#[tauri::command]
pub fn set_audio_device(
    state: State<'_, AppState>,
    kind: String,
    id: Option<String>,
) -> Result<()> {
    let audio = platform_audio(&state)?;
    let failed = || "Could not switch to that device.".to_owned();
    match (kind.as_str(), &id) {
        ("input", Some(id)) => audio
            .switch_recording_device(&livekit::RecordingDeviceId::from_unchecked_guid(id))
            .map_err(|_| failed())?,
        ("output", Some(id)) => audio
            .switch_playout_device(&livekit::PlayoutDeviceId::from_unchecked_guid(id))
            .map_err(|_| failed())?,
        ("input" | "output", None) => {}
        _ => return Err("Unknown device kind.".into()),
    }
    update_settings(&state, |s| {
        if kind == "input" {
            s.input_device = id
        } else {
            s.output_device = id
        }
    })?;
    Ok(())
}

#[tauri::command]
pub fn set_noise_suppression(state: State<'_, AppState>, enabled: bool) -> Result<()> {
    platform_audio(&state)?
        .configure_audio_processing(crate::session::processing(enabled))
        .map_err(|_| "Could not change noise suppression.".to_owned())?;
    update_settings(&state, |s| s.noise_suppression = enabled)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(id: &str, name: &str) -> Device {
        Device {
            id: id.into(),
            name: name.into(),
        }
    }

    #[test]
    fn default_aliases_fold_into_system_default() {
        let mac = fold_default(
            vec![
                device("0", "default (MacBook Air Microphone)"),
                device("1", "MacBook Air Microphone"),
                device("2", "iPhone Microphone"),
            ],
            None,
        );
        assert_eq!(mac.default_name.as_deref(), Some("MacBook Air Microphone"));
        assert_eq!(
            mac.devices,
            [
                device("1", "MacBook Air Microphone"),
                device("2", "iPhone Microphone")
            ]
        );

        let windows = fold_default(
            vec![
                device("a", "Default - Speakers (Realtek)"),
                device("b", "Communication - Headset (USB)"),
                device("c", "Speakers (Realtek)"),
            ],
            None,
        );
        assert_eq!(windows.default_name.as_deref(), Some("Speakers (Realtek)"));
        assert_eq!(windows.devices, [device("c", "Speakers (Realtek)")]);
    }

    #[test]
    fn a_selected_alias_stays_listed() {
        let list = fold_default(
            vec![device("0", "default (Mic)"), device("1", "Mic")],
            Some("0"),
        );
        assert_eq!(list.devices.len(), 2);
        assert_eq!(list.default_name, None);
    }
}
