//! Mergeable user state: favorites, recents, play counts, playlists,
//! playlist tombstones, and explicit preferred source overrides.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Playlist {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub track_ids: Vec<String>,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaylistTombstone {
    pub revision: u64,
    pub deleted_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreferredSource {
    #[serde(default)]
    pub source_id: Option<String>,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserState {
    #[serde(default)]
    pub favorites: BTreeSet<String>,
    #[serde(default)]
    pub recents: BTreeMap<String, i64>,
    #[serde(default)]
    pub play_counts: BTreeMap<String, u64>,
    #[serde(default)]
    pub playlists: BTreeMap<String, Playlist>,
    #[serde(default)]
    pub playlist_tombstones: BTreeMap<String, PlaylistTombstone>,
    #[serde(default)]
    pub preferred_sources: BTreeMap<String, PreferredSource>,
    #[serde(default)]
    pub updated_at: i64,
}

impl UserState {
    pub fn merge(&self, other: &Self) -> Self {
        let mut favorites = self.favorites.clone();
        favorites.extend(other.favorites.iter().cloned());

        let mut recents = self.recents.clone();
        for (id, stamp) in &other.recents {
            let entry = recents.entry(id.clone()).or_insert(*stamp);
            if *stamp > *entry {
                *entry = *stamp;
            }
        }

        let mut play_counts = self.play_counts.clone();
        for (id, count) in &other.play_counts {
            let entry = play_counts.entry(id.clone()).or_insert(*count);
            if *count > *entry {
                *entry = *count;
            }
        }

        let mut playlist_tombstones = self.playlist_tombstones.clone();
        for (id, tomb) in &other.playlist_tombstones {
            match playlist_tombstones.get(id) {
                Some(cur) if cur.revision > tomb.revision => {}
                Some(cur) if cur.revision == tomb.revision && cur.deleted_at >= tomb.deleted_at => {}
                _ => {
                    playlist_tombstones.insert(id.clone(), tomb.clone());
                }
            }
        }

        let mut playlists = self.playlists.clone();
        for (id, remote) in &other.playlists {
            match playlists.get(id) {
                Some(local) if local.revision > remote.revision => {}
                Some(local) if local.revision == remote.revision && local.updated_at >= remote.updated_at => {}
                _ => {
                    playlists.insert(id.clone(), remote.clone());
                }
            }
        }

        // Remove playlists masked by a tombstone whose revision >= playlist revision.
        playlists.retain(|id, p| {
            playlist_tombstones
                .get(id)
                .map(|t| p.revision > t.revision)
                .unwrap_or(true)
        });

        let mut preferred_sources = self.preferred_sources.clone();
        for (id, remote) in &other.preferred_sources {
            match preferred_sources.get(id) {
                Some(local) if local.updated_at >= remote.updated_at => {}
                _ => {
                    preferred_sources.insert(id.clone(), remote.clone());
                }
            }
        }

        Self {
            favorites,
            recents,
            play_counts,
            playlists,
            playlist_tombstones,
            preferred_sources,
            updated_at: self.updated_at.max(other.updated_at),
        }
    }
}
