//! App settings saved as JSON in the OS config directory.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::links::ServerAddress;

const MAX_RECENT_PER_SERVER: usize = 8;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SavedServer {
    #[serde(flatten)]
    pub address: ServerAddress,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RecentRoom {
    pub host: String,
    pub room: String,
    pub last_used: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub name: String,
    pub servers: Vec<SavedServer>,
    pub recent_rooms: Vec<RecentRoom>,
    pub input_device: Option<String>,
    pub output_device: Option<String>,
    pub noise_suppression: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            name: String::new(),
            servers: Vec::new(),
            recent_rooms: Vec::new(),
            input_device: None,
            output_device: None,
            noise_suppression: true,
        }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default()
    }

    /// Writes atomically so a crash never leaves a half-written file.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp: PathBuf = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(tmp, path)
    }

    /// Adds or updates a server; a new link for the same host replaces the old one.
    pub fn upsert_server(&mut self, server: SavedServer) {
        match self
            .servers
            .iter_mut()
            .find(|s| s.address.key() == server.address.key())
        {
            Some(existing) => *existing = server,
            None => self.servers.push(server),
        }
    }

    pub fn remove_server(&mut self, host: &str) {
        let key = host.to_ascii_lowercase();
        self.servers.retain(|s| s.address.key() != key);
        self.recent_rooms
            .retain(|r| r.host.to_ascii_lowercase() != key);
    }

    /// Replaces the server saved under `old_host` (keeping its place in the
    /// list) and moves its recent rooms to the new address. A different server
    /// already saved under the new address is dropped, so hosts stay unique.
    /// Returns false when `old_host` is not saved.
    pub fn replace_server(&mut self, old_host: &str, server: SavedServer) -> bool {
        let old_key = old_host.to_ascii_lowercase();
        let new_key = server.address.key();
        let Some(index) = self.servers.iter().position(|s| s.address.key() == old_key) else {
            return false;
        };
        let new_host = server.address.host.clone();
        self.servers[index] = server;
        let mut position = 0;
        self.servers.retain(|s| {
            let keep = position == index || s.address.key() != new_key;
            position += 1;
            keep
        });
        if old_key != new_key {
            for room in &mut self.recent_rooms {
                if room.host.to_ascii_lowercase() == old_key {
                    room.host = new_host.clone();
                }
            }
        }
        true
    }

    pub fn touch_room(&mut self, host: &str, room: &str, now: u64) {
        self.forget_room(host, room);
        self.recent_rooms.insert(
            0,
            RecentRoom {
                host: host.to_owned(),
                room: room.to_owned(),
                last_used: now,
            },
        );
        let mut count = 0;
        self.recent_rooms.retain(|entry| {
            if !entry.host.eq_ignore_ascii_case(host) {
                return true;
            }
            count += 1;
            count <= MAX_RECENT_PER_SERVER
        });
    }

    pub fn forget_room(&mut self, host: &str, room: &str) {
        self.recent_rooms
            .retain(|r| !(r.host.eq_ignore_ascii_case(host) && r.room == room));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(host: &str, name: &str) -> SavedServer {
        SavedServer {
            address: ServerAddress {
                host: host.into(),
                fingerprint: None,
            },
            name: name.into(),
        }
    }

    #[test]
    fn saves_and_loads() {
        let path =
            std::env::temp_dir().join(format!("couchline-settings-{}.json", std::process::id()));
        let mut settings = Settings {
            name: "Sam".into(),
            ..Default::default()
        };
        settings.upsert_server(server("a.example", "A"));
        settings.touch_room("a.example", "saved-room", 1);
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), settings);
        std::fs::remove_file(path).unwrap();
        assert_eq!(
            Settings::load(Path::new("/nonexistent/x.json")),
            Settings::default()
        );
    }

    #[test]
    fn replacing_a_server_keeps_its_place_and_moves_its_rooms() {
        let mut settings = Settings::default();
        settings.upsert_server(server("a.example", "A"));
        settings.upsert_server(server("b.example", "B"));
        settings.upsert_server(server("c.example", "C"));
        settings.touch_room("a.example", "room-a", 1);
        settings.touch_room("b.example", "room-b", 2);

        // Rename only.
        assert!(settings.replace_server("A.EXAMPLE", server("a.example", "Movie night")));
        assert_eq!(settings.servers[0].name, "Movie night");

        // New address: same slot, rooms follow, duplicate of the new host dropped.
        assert!(settings.replace_server("a.example", server("c.example", "Moved")));
        let hosts: Vec<_> = settings
            .servers
            .iter()
            .map(|s| s.address.host.as_str())
            .collect();
        assert_eq!(hosts, ["c.example", "b.example"]);
        assert_eq!(settings.servers[0].name, "Moved");
        let room_hosts: Vec<_> = settings
            .recent_rooms
            .iter()
            .map(|r| r.host.as_str())
            .collect();
        assert_eq!(room_hosts, ["b.example", "c.example"]);

        assert!(!settings.replace_server("missing.example", server("x.example", "X")));
    }

    #[test]
    fn servers_are_unique_by_host_and_rooms_are_bounded() {
        let mut settings = Settings::default();
        settings.upsert_server(server("A.example", "Old"));
        settings.upsert_server(server("a.example", "New"));
        assert_eq!(settings.servers.len(), 1);
        assert_eq!(settings.servers[0].name, "New");
        settings.upsert_server(server("b.example", "B"));
        settings.touch_room("b.example", "room-b", 1);
        for i in 0..12 {
            settings.touch_room("a.example", &format!("room{i}"), i);
        }
        settings.touch_room("a.example", "room5", 99);
        assert_eq!(settings.recent_rooms.len(), MAX_RECENT_PER_SERVER + 1);
        assert_eq!(settings.recent_rooms[0].room, "room5");
        settings.forget_room("A.example", "room5");
        assert!(!settings.recent_rooms.iter().any(|r| r.room == "room5"));
        settings.remove_server("a.example");
        assert_eq!(settings.servers.len(), 1);
        assert_eq!(settings.recent_rooms.len(), 1);
        assert_eq!(settings.recent_rooms[0].room, "room-b");
    }
}
