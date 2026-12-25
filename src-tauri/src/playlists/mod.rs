//! Gestion native des Playlists locales (`playlists.json`), export `.m3u8`
//! (iTunes / Musique en chemins absolus ou Sony PSP en chemins relatifs FAT32)
//! et export d'index léger JSON/CSV pour le futur serveur MCP (Issue #69).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use rand::RngExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::Manager;

use crate::exporter::path_guard::sanitize_filename_segment;
use crate::models::AudioTrackItem;
use crate::tagger::sanitizer::{SanitizeLevel, sanitize_path_segment_for_level};

pub const PLAYLISTS_FILENAME: &str = "playlists.json";
pub const PLAYLISTS_STORE_VERSION: u32 = 1;
pub const PLAYLISTS_EXPORT_SUBDIR: &str = "Playlists";
pub const PLAYLIST_COVERS_SUBDIR: &str = "playlist_covers";
pub const PLAYLIST_COVER_MAX_SIZE_PX: u32 = 600;
pub const LIBRARY_INDEX_JSON_FILENAME: &str = "tagcrate_library_index.json";
pub const LIBRARY_INDEX_CSV_FILENAME: &str = "tagcrate_library_index.csv";
const ALLOWED_COVER_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp"];

/// Masque JS `Number.MAX_SAFE_INTEGER` (53 bits) pour des IDs numériques stables JSON/JS.
const STABLE_ID_MASK: u64 = 0x001F_FFFF_FFFF_FFFF;

static PLAYLISTS_IO_LOCK: Mutex<()> = Mutex::new(());

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Génère un UUID v4 RFC 4122 à l'aide de `rand` déjà présent dans `Cargo.toml`.
pub fn generate_uuid_v4() -> String {
    let mut bytes = rand::rng().random::<[u8; 16]>();
    bytes[6] = (bytes[6] & 0x0F) | 0x40; // version 4
    bytes[8] = (bytes[8] & 0x3F) | 0x80; // variant RFC 4122
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15]
    )
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistTrackRef {
    pub id: String,
    pub file_path: String,
    pub title: String,
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_secs: Option<u64>,
    #[serde(default)]
    pub format: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bpm: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artwork_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_artwork_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embedded_artwork_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistTrackInput {
    pub file_path: String,
    pub title: String,
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub duration_secs: Option<u64>,
    #[serde(default)]
    pub format: String,
    #[serde(default)]
    pub bpm: Option<u16>,
    #[serde(default)]
    pub initial_key: Option<String>,
    #[serde(default)]
    pub artwork_url: Option<String>,
    #[serde(default)]
    pub local_artwork_path: Option<String>,
    #[serde(default)]
    pub embedded_artwork_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Playlist {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover_path: Option<String>,
    pub order: usize,
    pub created_at: u64,
    pub updated_at: u64,
    #[serde(default)]
    pub tracks: Vec<PlaylistTrackRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistsStore {
    pub version: u32,
    pub updated_at_ms: u64,
    #[serde(default)]
    pub playlists: Vec<Playlist>,
}

impl Default for PlaylistsStore {
    fn default() -> Self {
        Self {
            version: PLAYLISTS_STORE_VERSION,
            updated_at_ms: 0,
            playlists: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum M3u8TargetMode {
    #[default]
    ItunesMusic,
    PspRelative,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct M3u8ExportResult {
    pub exported_files: Vec<String>,
    pub output_directory: String,
    pub track_count: usize,
    pub mode: M3u8TargetMode,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum LibraryIndexFormat {
    #[default]
    Json,
    Csv,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LibraryIndexEntry {
    pub id: u64,
    pub artist: String,
    pub album_artist: String,
    pub title: String,
    pub album: String,
    pub genre: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub year: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bpm: Option<u16>,
    pub key: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LibraryIndexExportResult {
    pub file_path: String,
    pub format: LibraryIndexFormat,
    pub entry_count: usize,
}

/// Résout le chemin de `playlists.json` dans le dossier applicatif TagCrate.
pub fn resolve_playlists_file_path(app: Option<&tauri::AppHandle>) -> PathBuf {
    if let Some(handle) = app
        && let Ok(data_dir) = handle.path().app_data_dir()
    {
        return data_dir.join(PLAYLISTS_FILENAME);
    }

    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join(PLAYLISTS_FILENAME)
}

/// Résout le dossier interne dédié aux pochettes personnalisées des playlists (`<app_data>/playlist_covers`).
pub fn resolve_playlist_covers_dir(store_path: &Path) -> PathBuf {
    store_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .join(PLAYLIST_COVERS_SUBDIR)
}

fn cleanup_playlist_cover_files(covers_dir: &Path, playlist_id: &str, keep_path: Option<&Path>) {
    let safe_id = sanitize_filename_segment(playlist_id);
    for ext in ALLOWED_COVER_EXTENSIONS {
        let candidate = covers_dir.join(format!("{safe_id}.{ext}"));
        if let Some(keep) = keep_path
            && candidate == keep
        {
            continue;
        }
        if candidate.is_file() {
            let _ = fs::remove_file(&candidate);
        }
    }
}

fn write_bytes_atomically(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|err| {
            format!(
                "Impossible de créer le dossier {} : {err}",
                parent.display()
            )
        })?;
    }

    let tmp_path = path.with_extension("cover.tmp");
    fs::write(&tmp_path, bytes).map_err(|err| {
        format!(
            "Impossible d'écrire la pochette temporaire {} : {err}",
            tmp_path.display()
        )
    })?;

    if fs::rename(&tmp_path, path).is_err() {
        fs::write(path, bytes).map_err(|err| {
            let _ = fs::remove_file(&tmp_path);
            format!(
                "Impossible d'enregistrer la pochette {} : {err}",
                path.display()
            )
        })?;
        let _ = fs::remove_file(&tmp_path);
    }

    Ok(())
}
fn write_file_atomically(path: &Path, content: &str, tmp_extension: &str) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|err| {
            format!(
                "Impossible de créer le dossier {} : {err}",
                parent.display()
            )
        })?;
    }

    let tmp_path = path.with_extension(tmp_extension);
    fs::write(&tmp_path, content).map_err(|err| {
        format!(
            "Impossible d'écrire le fichier temporaire {} : {err}",
            tmp_path.display()
        )
    })?;

    if fs::rename(&tmp_path, path).is_err() {
        fs::write(path, content).map_err(|err| {
            let _ = fs::remove_file(&tmp_path);
            format!(
                "Impossible d'enregistrer le fichier {} : {err}",
                path.display()
            )
        })?;
        let _ = fs::remove_file(&tmp_path);
    }

    Ok(())
}

fn load_store_unlocked(path: &Path) -> Result<PlaylistsStore, String> {
    if !path.is_file() {
        return Ok(PlaylistsStore::default());
    }

    let raw = fs::read_to_string(path)
        .map_err(|err| format!("Impossible de lire {} : {err}", path.display()))?;
    if raw.trim().is_empty() {
        return Ok(PlaylistsStore::default());
    }

    let mut store: PlaylistsStore = serde_json::from_str(&raw)
        .map_err(|err| format!("Fichier playlists.json corrompu ou invalide : {err}"))?;
    store.version = PLAYLISTS_STORE_VERSION;
    store.playlists.sort_by_key(|p| (p.order, p.created_at));
    for (idx, playlist) in store.playlists.iter_mut().enumerate() {
        playlist.order = idx;
    }
    Ok(store)
}

fn save_store_unlocked(path: &Path, store: &mut PlaylistsStore) -> Result<(), String> {
    store.version = PLAYLISTS_STORE_VERSION;
    store.updated_at_ms = now_epoch_ms();
    for (idx, playlist) in store.playlists.iter_mut().enumerate() {
        playlist.order = idx;
    }

    let json = serde_json::to_string_pretty(store)
        .map_err(|err| format!("Impossible de sérialiser playlists.json : {err}"))?;
    write_file_atomically(path, &json, "json.tmp")
}

fn normalize_playlist_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Le nom de la playlist ne peut pas être vide.".to_string());
    }
    Ok(trimmed.to_string())
}

fn normalize_optional_text(raw: Option<String>) -> Option<String> {
    raw.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn normalize_track_format(raw_format: &str, file_path: &str) -> String {
    let cleaned = raw_format.trim().trim_start_matches('.').to_ascii_uppercase();
    if !cleaned.is_empty() {
        return cleaned;
    }
    Path::new(file_path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_uppercase())
        .unwrap_or_else(|| "AUDIO".to_string())
}

fn build_track_ref(input: PlaylistTrackInput) -> PlaylistTrackRef {
    let file_path = input.file_path.trim().to_string();
    let format = normalize_track_format(&input.format, &file_path);
    let fallback_title = Path::new(&file_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Sans titre")
        .to_string();
    let title = {
        let t = input.title.trim();
        if t.is_empty() {
            fallback_title
        } else {
            t.to_string()
        }
    };
    let artist = {
        let a = input.artist.trim();
        if a.is_empty() {
            "Artiste inconnu".to_string()
        } else {
            a.to_string()
        }
    };
    PlaylistTrackRef {
        id: generate_uuid_v4(),
        file_path,
        title,
        artist,
        album: input.album.trim().to_string(),
        duration_secs: input.duration_secs.filter(|&d| d > 0),
        format,
        bpm: input.bpm.filter(|&b| b > 0),
        initial_key: normalize_optional_text(input.initial_key),
        artwork_url: normalize_optional_text(input.artwork_url),
        local_artwork_path: normalize_optional_text(input.local_artwork_path),
        embedded_artwork_path: normalize_optional_text(input.embedded_artwork_path),
    }
}

fn paths_match_for_dedup(a: &str, b: &str) -> bool {
    if cfg!(target_os = "windows") {
        a.trim().eq_ignore_ascii_case(b.trim())
    } else {
        a.trim() == b.trim()
    }
}

pub fn list_playlists_at_path(path: &Path) -> Result<Vec<Playlist>, String> {
    let _guard = PLAYLISTS_IO_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let store = load_store_unlocked(path)?;
    Ok(store.playlists)
}

pub fn create_playlist_at_path(
    path: &Path,
    name: &str,
    description: Option<String>,
) -> Result<Playlist, String> {
    let clean_name = normalize_playlist_name(name)?;
    let _guard = PLAYLISTS_IO_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut store = load_store_unlocked(path)?;
    let now = now_epoch_ms();
    let playlist = Playlist {
        id: generate_uuid_v4(),
        name: clean_name,
        description: normalize_optional_text(description),
        cover_path: None,
        order: store.playlists.len(),
        created_at: now,
        updated_at: now,
        tracks: Vec::new(),
    };
    store.playlists.push(playlist.clone());
    save_store_unlocked(path, &mut store)?;
    Ok(playlist)
}

pub fn rename_playlist_at_path(
    path: &Path,
    playlist_id: &str,
    name: &str,
    description: Option<String>,
) -> Result<Playlist, String> {
    let clean_name = normalize_playlist_name(name)?;
    let _guard = PLAYLISTS_IO_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut store = load_store_unlocked(path)?;
    let Some(playlist) = store.playlists.iter_mut().find(|p| p.id == playlist_id) else {
        return Err("Playlist introuvable.".to_string());
    };
    playlist.name = clean_name;
    if description.is_some() {
        playlist.description = normalize_optional_text(description);
    }
    playlist.updated_at = now_epoch_ms();
    let updated = playlist.clone();
    save_store_unlocked(path, &mut store)?;
    Ok(updated)
}

pub fn update_playlist_details_at_path(
    path: &Path,
    playlist_id: &str,
    name: &str,
    description: Option<String>,
) -> Result<Playlist, String> {
    let clean_name = normalize_playlist_name(name)?;
    let _guard = PLAYLISTS_IO_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut store = load_store_unlocked(path)?;
    let Some(playlist) = store.playlists.iter_mut().find(|p| p.id == playlist_id) else {
        return Err("Playlist introuvable.".to_string());
    };
    playlist.name = clean_name;
    playlist.description = normalize_optional_text(description);
    playlist.updated_at = now_epoch_ms();
    let updated = playlist.clone();
    save_store_unlocked(path, &mut store)?;
    Ok(updated)
}

pub fn set_playlist_cover_at_path(
    path: &Path,
    playlist_id: &str,
    source_image_path: &Path,
) -> Result<Playlist, String> {
    if !source_image_path.is_file() {
        return Err(format!(
            "Image introuvable : {}",
            source_image_path.display()
        ));
    }
    let ext = source_image_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    if !ALLOWED_COVER_EXTENSIONS.contains(&ext.as_str()) {
        return Err(
            "Format d'image non pris en charge (formats acceptés : PNG, JPG, JPEG, WEBP)."
                .to_string(),
        );
    }

    let raw_artwork = crate::tagger::load_local_artwork(source_image_path)?;
    let (final_bytes, final_ext) =
        match crate::ffmpeg::resize_artwork_to_baseline_jpeg(&raw_artwork, PLAYLIST_COVER_MAX_SIZE_PX)
        {
            Ok(processed) => (processed.bytes, "jpg"),
            Err(_) => {
                let fallback_ext = match ext.as_str() {
                    "png" => "png",
                    "webp" => "webp",
                    _ => "jpg",
                };
                (raw_artwork.bytes, fallback_ext)
            }
        };

    let _guard = PLAYLISTS_IO_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut store = load_store_unlocked(path)?;
    let Some(playlist) = store.playlists.iter_mut().find(|p| p.id == playlist_id) else {
        return Err("Playlist introuvable.".to_string());
    };

    let covers_dir = resolve_playlist_covers_dir(path);
    let safe_id = sanitize_filename_segment(playlist_id);
    let dest_path = covers_dir.join(format!("{safe_id}.{final_ext}"));
    write_bytes_atomically(&dest_path, &final_bytes)?;
    cleanup_playlist_cover_files(&covers_dir, playlist_id, Some(&dest_path));

    playlist.cover_path = Some(dest_path.to_string_lossy().into_owned());
    playlist.updated_at = now_epoch_ms();
    let updated = playlist.clone();
    save_store_unlocked(path, &mut store)?;
    Ok(updated)
}

pub fn clear_playlist_cover_at_path(path: &Path, playlist_id: &str) -> Result<Playlist, String> {
    let _guard = PLAYLISTS_IO_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut store = load_store_unlocked(path)?;
    let Some(playlist) = store.playlists.iter_mut().find(|p| p.id == playlist_id) else {
        return Err("Playlist introuvable.".to_string());
    };

    let covers_dir = resolve_playlist_covers_dir(path);
    cleanup_playlist_cover_files(&covers_dir, playlist_id, None);
    playlist.cover_path = None;
    playlist.updated_at = now_epoch_ms();
    let updated = playlist.clone();
    save_store_unlocked(path, &mut store)?;
    Ok(updated)
}

pub fn delete_playlist_at_path(path: &Path, playlist_id: &str) -> Result<Vec<Playlist>, String> {
    let _guard = PLAYLISTS_IO_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut store = load_store_unlocked(path)?;
    let before = store.playlists.len();
    store.playlists.retain(|p| p.id != playlist_id);
    if store.playlists.len() == before {
        return Err("Playlist introuvable.".to_string());
    }
    let covers_dir = resolve_playlist_covers_dir(path);
    cleanup_playlist_cover_files(&covers_dir, playlist_id, None);
    save_store_unlocked(path, &mut store)?;
    Ok(store.playlists)
}

pub fn reorder_playlists_at_path(
    path: &Path,
    ordered_ids: &[String],
) -> Result<Vec<Playlist>, String> {
    let _guard = PLAYLISTS_IO_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut store = load_store_unlocked(path)?;
    let mut by_id: HashMap<String, Playlist> = store
        .playlists
        .drain(..)
        .map(|p| (p.id.clone(), p))
        .collect();
    let mut reordered = Vec::with_capacity(by_id.len());
    let mut seen = HashSet::new();

    for id in ordered_ids {
        if seen.insert(id.clone())
            && let Some(playlist) = by_id.remove(id)
        {
            reordered.push(playlist);
        }
    }

    let mut remaining: Vec<Playlist> = by_id.into_values().collect();
    remaining.sort_by_key(|p| (p.order, p.created_at));
    reordered.extend(remaining);

    let now = now_epoch_ms();
    for (idx, playlist) in reordered.iter_mut().enumerate() {
        if playlist.order != idx {
            playlist.order = idx;
            playlist.updated_at = now;
        }
    }

    store.playlists = reordered;
    save_store_unlocked(path, &mut store)?;
    Ok(store.playlists)
}

pub fn add_tracks_to_playlist_at_path(
    path: &Path,
    playlist_id: &str,
    tracks: Vec<PlaylistTrackInput>,
) -> Result<Playlist, String> {
    let _guard = PLAYLISTS_IO_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut store = load_store_unlocked(path)?;
    let Some(playlist) = store.playlists.iter_mut().find(|p| p.id == playlist_id) else {
        return Err("Playlist introuvable.".to_string());
    };

    let mut added_any = false;
    for input in tracks {
        let candidate_path = input.file_path.trim();
        if candidate_path.is_empty() {
            continue;
        }
        let already_exists = playlist
            .tracks
            .iter()
            .any(|t| paths_match_for_dedup(&t.file_path, candidate_path));
        if !already_exists {
            playlist.tracks.push(build_track_ref(input));
            added_any = true;
        }
    }

    if added_any {
        playlist.updated_at = now_epoch_ms();
    }
    let updated = playlist.clone();
    save_store_unlocked(path, &mut store)?;
    Ok(updated)
}

pub fn remove_track_from_playlist_at_path(
    path: &Path,
    playlist_id: &str,
    track_entry_id: &str,
) -> Result<Playlist, String> {
    let _guard = PLAYLISTS_IO_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut store = load_store_unlocked(path)?;
    let Some(playlist) = store.playlists.iter_mut().find(|p| p.id == playlist_id) else {
        return Err("Playlist introuvable.".to_string());
    };
    let before = playlist.tracks.len();
    playlist.tracks.retain(|t| t.id != track_entry_id);
    if playlist.tracks.len() == before {
        return Err("Piste introuvable dans cette playlist.".to_string());
    }
    playlist.updated_at = now_epoch_ms();
    let updated = playlist.clone();
    save_store_unlocked(path, &mut store)?;
    Ok(updated)
}

pub fn reorder_playlist_tracks_at_path(
    path: &Path,
    playlist_id: &str,
    ordered_track_ids: &[String],
) -> Result<Playlist, String> {
    let _guard = PLAYLISTS_IO_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut store = load_store_unlocked(path)?;
    let Some(playlist) = store.playlists.iter_mut().find(|p| p.id == playlist_id) else {
        return Err("Playlist introuvable.".to_string());
    };

    let original_order = playlist.tracks.clone();
    let mut by_id: HashMap<String, PlaylistTrackRef> = playlist
        .tracks
        .drain(..)
        .map(|t| (t.id.clone(), t))
        .collect();
    let mut reordered = Vec::with_capacity(original_order.len());
    let mut seen = HashSet::new();

    for id in ordered_track_ids {
        if seen.insert(id.clone())
            && let Some(track) = by_id.remove(id)
        {
            reordered.push(track);
        }
    }

    // Conserve tout élément non listé dans son ordre d'origine.
    for track in original_order {
        if let Some(remaining) = by_id.remove(&track.id) {
            reordered.push(remaining);
        }
    }

    playlist.tracks = reordered;
    playlist.updated_at = now_epoch_ms();
    let updated = playlist.clone();
    save_store_unlocked(path, &mut store)?;
    Ok(updated)
}

pub fn transfer_track_between_playlists_at_path(
    path: &Path,
    source_playlist_id: &str,
    target_playlist_id: &str,
    track_entry_id: &str,
    copy: bool,
) -> Result<Vec<Playlist>, String> {
    if source_playlist_id == target_playlist_id {
        return Err("Les playlists source et cible doivent être différentes.".to_string());
    }

    let _guard = PLAYLISTS_IO_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut store = load_store_unlocked(path)?;

    let source_idx = store
        .playlists
        .iter()
        .position(|p| p.id == source_playlist_id)
        .ok_or_else(|| "Playlist source introuvable.".to_string())?;
    let target_idx = store
        .playlists
        .iter()
        .position(|p| p.id == target_playlist_id)
        .ok_or_else(|| "Playlist cible introuvable.".to_string())?;

    let track_pos = store.playlists[source_idx]
        .tracks
        .iter()
        .position(|t| t.id == track_entry_id)
        .ok_or_else(|| "Piste introuvable dans la playlist source.".to_string())?;

    let track_to_transfer = if copy {
        store.playlists[source_idx].tracks[track_pos].clone()
    } else {
        store.playlists[source_idx].tracks.remove(track_pos)
    };

    let now = now_epoch_ms();
    if !copy {
        store.playlists[source_idx].updated_at = now;
    }

    let target = &mut store.playlists[target_idx];
    let already_in_target = target
        .tracks
        .iter()
        .any(|t| paths_match_for_dedup(&t.file_path, &track_to_transfer.file_path));
    if !already_in_target {
        let mut cloned = track_to_transfer;
        cloned.id = generate_uuid_v4();
        target.tracks.push(cloned);
        target.updated_at = now;
    }

    save_store_unlocked(path, &mut store)?;
    Ok(store.playlists)
}

fn strip_windows_verbatim_prefix(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('"');
    if let Some(unc) = trimmed.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else if let Some(stripped) = trimmed.strip_prefix(r"\\?\") {
        stripped.to_string()
    } else {
        trimmed.to_string()
    }
}

fn sanitize_m3u8_text(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn sanitize_m3u8_path_line(raw: &str) -> String {
    strip_windows_verbatim_prefix(raw)
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_string()
}

fn sanitize_fat32_filename_keep_ext(file_name: &str) -> String {
    let path = Path::new(file_name);
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file_name);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());

    let clean_stem = sanitize_filename_segment(&sanitize_path_segment_for_level(
        stem,
        SanitizeLevel::Fat32,
    ));
    match ext {
        Some(e) if !e.is_empty() => format!("{clean_stem}.{e}"),
        _ => clean_stem,
    }
}

fn compute_psp_relative_path(output_dir: &Path, raw_track_path: &str) -> String {
    let clean_base = strip_windows_verbatim_prefix(&output_dir.to_string_lossy());
    let clean_target = strip_windows_verbatim_prefix(raw_track_path);
    let base_path = Path::new(&clean_base);
    let target_path = Path::new(&clean_target);

    let base_comps: Vec<Component<'_>> = base_path.components().collect();
    let target_comps: Vec<Component<'_>> = target_path.components().collect();

    let mut common = 0usize;
    while common < base_comps.len() && common < target_comps.len() {
        let matches = match (base_comps[common], target_comps[common]) {
            (Component::Prefix(a), Component::Prefix(b)) => a
                .as_os_str()
                .to_string_lossy()
                .eq_ignore_ascii_case(&b.as_os_str().to_string_lossy()),
            (Component::RootDir, Component::RootDir) => true,
            (Component::Normal(a), Component::Normal(b)) if cfg!(target_os = "windows") => a
                .to_string_lossy()
                .eq_ignore_ascii_case(&b.to_string_lossy()),
            (a, b) => a == b,
        };
        if !matches {
            break;
        }
        common += 1;
    }

    let has_usable_root = common > 0
        && target_comps.len() > common
        && !matches!(
            (base_comps.first(), target_comps.first()),
            (Some(Component::Prefix(_)), Some(Component::Prefix(_))) if common < 1
        );

    if has_usable_root {
        let mut rel_parts = Vec::new();
        for comp in &base_comps[common..] {
            if matches!(comp, Component::Normal(_)) {
                rel_parts.push("..".to_string());
            }
        }
        let target_tail = &target_comps[common..];
        for (idx, comp) in target_tail.iter().enumerate() {
            if let Component::Normal(seg) = comp {
                let raw_seg = seg.to_string_lossy();
                let is_last = idx + 1 == target_tail.len();
                let clean_seg = if is_last {
                    sanitize_fat32_filename_keep_ext(&raw_seg)
                } else {
                    sanitize_filename_segment(&sanitize_path_segment_for_level(
                        &raw_seg,
                        SanitizeLevel::Fat32,
                    ))
                };
                rel_parts.push(clean_seg);
            }
        }
        if !rel_parts.is_empty() {
            return rel_parts.join("/");
        }
    }

    // Repli propre Sony PSP : dossier ../MUSIC/ avec nom nettoyé FAT32.
    let file_name = target_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("track.mp3");
    format!("../MUSIC/{}", sanitize_fat32_filename_keep_ext(file_name))
}

/// Génère le contenu texte UTF-8 d'un fichier `.m3u8` conforme `#EXTM3U`.
/// - Mode `iTunes / Musique` : `#EXTM3U`, directive standard `#PLAYLIST:<nom>`, `#EXTINF:<durée>,<Artiste> - <Titre>`, chemins absolus propres.
/// - Mode `Sony PSP / Relatif` : format minimaliste strict (`#EXTM3U`, `#EXTINF`, chemins relatifs `/` sans antislash ni caractères illégaux FAT32).
pub fn format_playlist_m3u8(
    playlist: &Playlist,
    output_dir: &Path,
    mode: M3u8TargetMode,
) -> String {
    let mut out = String::from("#EXTM3U\n");
    if mode == M3u8TargetMode::ItunesMusic {
        let clean_name = sanitize_m3u8_text(&playlist.name);
        if !clean_name.is_empty() {
            out.push_str(&format!("#PLAYLIST:{clean_name}\n"));
        }
    }

    for track in &playlist.tracks {
        let track_line = match mode {
            M3u8TargetMode::ItunesMusic => sanitize_m3u8_path_line(&track.file_path),
            M3u8TargetMode::PspRelative => {
                compute_psp_relative_path(output_dir, &track.file_path).replace('\\', "/")
            }
        };
        if track_line.is_empty() {
            continue;
        }
        let duration = track.duration_secs.map(|d| d as i64).unwrap_or(-1);
        let artist = sanitize_m3u8_text(&track.artist);
        let title = sanitize_m3u8_text(&track.title);
        let label = match (artist.is_empty(), title.is_empty()) {
            (false, false) => format!("{artist} - {title}"),
            (true, false) => title,
            (false, true) => artist,
            (true, true) => "Sans titre".to_string(),
        };
        out.push_str(&format!("#EXTINF:{duration},{label}\n"));
        out.push_str(&track_line);
        out.push('\n');
    }
    out
}

fn build_m3u8_filename(playlist_name: &str, mode: M3u8TargetMode) -> String {
    let cleaned_name = sanitize_m3u8_text(playlist_name);
    let raw_stem = match mode {
        M3u8TargetMode::ItunesMusic => sanitize_filename_segment(&cleaned_name),
        M3u8TargetMode::PspRelative => sanitize_filename_segment(&sanitize_path_segment_for_level(
            &cleaned_name,
            SanitizeLevel::Fat32,
        )),
    };
    let capped: String = raw_stem
        .chars()
        .take(80)
        .collect::<String>()
        .trim_end_matches(['.', ' '])
        .to_string();
    let final_stem = if capped.is_empty() {
        "Playlist".to_string()
    } else {
        capped
    };
    format!("{final_stem}.m3u8")
}

/// Exporte une playlist (`Some(id)`) ou toutes les playlists (`None`) en `.m3u8` UTF-8.
pub fn export_playlists_m3u8_at_path(
    store_path: &Path,
    output_dir: &Path,
    playlist_id: Option<&str>,
    mode: M3u8TargetMode,
) -> Result<M3u8ExportResult, String> {
    let playlists = list_playlists_at_path(store_path)?;
    let targets: Vec<Playlist> = match playlist_id {
        Some(id) => {
            let found = playlists
                .into_iter()
                .find(|p| p.id == id)
                .ok_or_else(|| "Playlist introuvable.".to_string())?;
            vec![found]
        }
        None => {
            if playlists.is_empty() {
                return Err("Aucune playlist à exporter.".to_string());
            }
            playlists
        }
    };

    fs::create_dir_all(output_dir).map_err(|err| {
        format!(
            "Impossible de créer le dossier d'export des playlists {} : {err}",
            output_dir.display()
        )
    })?;

    let mut exported_files = Vec::with_capacity(targets.len());
    let mut used_names = HashSet::new();
    let mut total_tracks = 0usize;

    for playlist in &targets {
        let base_name = build_m3u8_filename(&playlist.name, mode);
        let mut final_name = base_name.clone();
        let mut counter = 1usize;
        while !used_names.insert(final_name.to_lowercase()) {
            let stem = base_name.strip_suffix(".m3u8").unwrap_or(&base_name);
            final_name = format!("{stem} ({counter}).m3u8");
            counter += 1;
        }

        let target_path = output_dir.join(final_name);
        let content = format_playlist_m3u8(playlist, output_dir, mode);
        write_file_atomically(&target_path, &content, "m3u8.tmp")?;
        exported_files.push(target_path.to_string_lossy().into_owned());
        total_tracks += playlist.tracks.len();
    }

    Ok(M3u8ExportResult {
        exported_files,
        output_directory: output_dir.to_string_lossy().into_owned(),
        track_count: total_tracks,
        mode,
    })
}

/// Calcule un identifiant numérique stable (`1..=2^53-1`) dérivé de SHA-256 du chemin normalisé.
pub fn compute_stable_track_id(path: &str) -> u64 {
    let normalized = strip_windows_verbatim_prefix(path).replace('\\', "/");
    let key = if cfg!(target_os = "windows") {
        normalized.to_lowercase()
    } else {
        normalized
    };
    let digest = Sha256::digest(key.as_bytes());
    let raw = u64::from_be_bytes([
        digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7],
    ]);
    let masked = raw & STABLE_ID_MASK;
    if masked == 0 { 1 } else { masked }
}

/// Construit l'index léger JSON/CSV de la bibliothèque pour le futur MCP / Phase 2.
pub fn build_library_index(tracks: &[AudioTrackItem]) -> Vec<LibraryIndexEntry> {
    let mut used_ids = HashSet::with_capacity(tracks.len());
    let mut entries = Vec::with_capacity(tracks.len());

    for track in tracks {
        let path = track
            .exported_path
            .as_deref()
            .filter(|p| !p.trim().is_empty())
            .unwrap_or(&track.source_path)
            .to_string();

        let mut id = compute_stable_track_id(&path);
        while !used_ids.insert(id) {
            id = (id + 1) & STABLE_ID_MASK;
            if id == 0 {
                id = 1;
            }
        }

        let meta = track.metadata.as_ref();
        let fallback_title = Path::new(&track.file_name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&track.file_name)
            .to_string();

        entries.push(LibraryIndexEntry {
            id,
            artist: meta.map(|m| m.artist.clone()).unwrap_or_default(),
            album_artist: meta.map(|m| m.album_artist.clone()).unwrap_or_default(),
            title: meta.map(|m| m.title.clone()).unwrap_or(fallback_title),
            album: meta.map(|m| m.album.clone()).unwrap_or_default(),
            genre: meta.and_then(|m| m.genre.clone()).unwrap_or_default(),
            year: meta.and_then(|m| m.year),
            bpm: meta.and_then(|m| m.bpm),
            key: meta.and_then(|m| m.initial_key.clone()).unwrap_or_default(),
            path,
        });
    }

    entries
}

fn escape_csv_field(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

pub fn format_library_index_csv(entries: &[LibraryIndexEntry]) -> String {
    let mut out = String::from("id,artist,album_artist,title,album,genre,year,bpm,key,path\n");
    for entry in entries {
        let year_str = entry.year.map(|y| y.to_string()).unwrap_or_default();
        let bpm_str = entry.bpm.map(|b| b.to_string()).unwrap_or_default();
        let fields = [
            entry.id.to_string(),
            escape_csv_field(&entry.artist),
            escape_csv_field(&entry.album_artist),
            escape_csv_field(&entry.title),
            escape_csv_field(&entry.album),
            escape_csv_field(&entry.genre),
            year_str,
            bpm_str,
            escape_csv_field(&entry.key),
            escape_csv_field(&entry.path),
        ];
        out.push_str(&fields.join(","));
        out.push('\n');
    }
    out
}

/// Exporte l'index léger JSON ou CSV de la bibliothèque vers `output_dir`.
pub fn export_library_index_to_dir(
    tracks: &[AudioTrackItem],
    output_dir: &Path,
    format: LibraryIndexFormat,
) -> Result<LibraryIndexExportResult, String> {
    fs::create_dir_all(output_dir).map_err(|err| {
        format!(
            "Impossible de créer le dossier d'export de l'index {} : {err}",
            output_dir.display()
        )
    })?;

    let entries = build_library_index(tracks);
    let (file_name, tmp_ext, content) = match format {
        LibraryIndexFormat::Json => {
            let json = serde_json::to_string_pretty(&entries)
                .map_err(|err| format!("Impossible de sérialiser l'index JSON : {err}"))?;
            (LIBRARY_INDEX_JSON_FILENAME, "json.tmp", json)
        }
        LibraryIndexFormat::Csv => (
            LIBRARY_INDEX_CSV_FILENAME,
            "csv.tmp",
            format_library_index_csv(&entries),
        ),
    };

    let target_path = output_dir.join(file_name);
    write_file_atomically(&target_path, &content, tmp_ext)?;

    Ok(LibraryIndexExportResult {
        file_path: target_path.to_string_lossy().into_owned(),
        format,
        entry_count: entries.len(),
    })
}

pub fn list_playlists(app: &tauri::AppHandle) -> Result<Vec<Playlist>, String> {
    let path = resolve_playlists_file_path(Some(app));
    list_playlists_at_path(&path)
}

pub fn create_playlist(
    app: &tauri::AppHandle,
    name: &str,
    description: Option<String>,
) -> Result<Playlist, String> {
    let path = resolve_playlists_file_path(Some(app));
    create_playlist_at_path(&path, name, description)
}

pub fn rename_playlist(
    app: &tauri::AppHandle,
    playlist_id: &str,
    name: &str,
    description: Option<String>,
) -> Result<Playlist, String> {
    let path = resolve_playlists_file_path(Some(app));
    rename_playlist_at_path(&path, playlist_id, name, description)
}

pub fn update_playlist_details(
    app: &tauri::AppHandle,
    playlist_id: &str,
    name: &str,
    description: Option<String>,
) -> Result<Playlist, String> {
    let path = resolve_playlists_file_path(Some(app));
    update_playlist_details_at_path(&path, playlist_id, name, description)
}

pub fn set_playlist_cover(
    app: &tauri::AppHandle,
    playlist_id: &str,
    source_image_path: &Path,
) -> Result<Playlist, String> {
    let path = resolve_playlists_file_path(Some(app));
    set_playlist_cover_at_path(&path, playlist_id, source_image_path)
}

pub fn clear_playlist_cover(
    app: &tauri::AppHandle,
    playlist_id: &str,
) -> Result<Playlist, String> {
    let path = resolve_playlists_file_path(Some(app));
    clear_playlist_cover_at_path(&path, playlist_id)
}

pub fn delete_playlist(app: &tauri::AppHandle, playlist_id: &str) -> Result<Vec<Playlist>, String> {
    let path = resolve_playlists_file_path(Some(app));
    delete_playlist_at_path(&path, playlist_id)
}

pub fn reorder_playlists(
    app: &tauri::AppHandle,
    ordered_ids: &[String],
) -> Result<Vec<Playlist>, String> {
    let path = resolve_playlists_file_path(Some(app));
    reorder_playlists_at_path(&path, ordered_ids)
}

pub fn add_tracks_to_playlist(
    app: &tauri::AppHandle,
    playlist_id: &str,
    tracks: Vec<PlaylistTrackInput>,
) -> Result<Playlist, String> {
    let path = resolve_playlists_file_path(Some(app));
    add_tracks_to_playlist_at_path(&path, playlist_id, tracks)
}

pub fn remove_track_from_playlist(
    app: &tauri::AppHandle,
    playlist_id: &str,
    track_entry_id: &str,
) -> Result<Playlist, String> {
    let path = resolve_playlists_file_path(Some(app));
    remove_track_from_playlist_at_path(&path, playlist_id, track_entry_id)
}

pub fn reorder_playlist_tracks(
    app: &tauri::AppHandle,
    playlist_id: &str,
    ordered_track_ids: &[String],
) -> Result<Playlist, String> {
    let path = resolve_playlists_file_path(Some(app));
    reorder_playlist_tracks_at_path(&path, playlist_id, ordered_track_ids)
}

pub fn transfer_track_between_playlists(
    app: &tauri::AppHandle,
    source_playlist_id: &str,
    target_playlist_id: &str,
    track_entry_id: &str,
    copy: bool,
) -> Result<Vec<Playlist>, String> {
    let path = resolve_playlists_file_path(Some(app));
    transfer_track_between_playlists_at_path(
        &path,
        source_playlist_id,
        target_playlist_id,
        track_entry_id,
        copy,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{MetadataSource, TrackMetadata, TrackStatus};

    fn temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock error")
            .as_nanos();
        std::env::temp_dir().join(format!(
            "tagcrate_playlists_{label}_{}_{nanos}",
            std::process::id()
        ))
    }

    fn sample_track_input(path: &str, artist: &str, title: &str, duration: u64) -> PlaylistTrackInput {
        PlaylistTrackInput {
            file_path: path.to_string(),
            title: title.to_string(),
            artist: artist.to_string(),
            album: "Album Test".to_string(),
            duration_secs: Some(duration),
            format: "mp3".to_string(),
            bpm: Some(124),
            initial_key: Some("8A".to_string()),
            artwork_url: None,
            local_artwork_path: None,
            embedded_artwork_path: None,
        }
    }

    fn sample_library_track(path: &str, artist: &str, title: &str, album: &str) -> AudioTrackItem {
        AudioTrackItem {
            id: format!("lib_{title}"),
            source_path: path.to_string(),
            file_name: format!("{artist} - {title}.mp3"),
            parent_folder: "Set".to_string(),
            extension: "MP3".to_string(),
            size_bytes: 4_096_000,
            has_protected_keyword: false,
            status: TrackStatus::Completed,
            metadata: Some(TrackMetadata {
                title: title.to_string(),
                artist: artist.to_string(),
                album_artist: artist.to_string(),
                album: album.to_string(),
                track_number: Some(1),
                track_total: Some(10),
                disc_number: Some(1),
                disc_total: Some(1),
                year: Some(2024),
                genre: Some("House".to_string()),
                artwork_url: None,
                is_compilation: false,
                source: Some(MetadataSource::AppleMusic),
                lyrics: None,
                synced_lyrics: None,
                bpm: Some(126),
                initial_key: Some("8A".to_string()),
            }),
            exported_path: Some(path.to_string()),
            local_artwork_path: None,
            embedded_artwork_path: None,
            review_reason: None,
            candidates: Vec::new(),
            last_query_used: None,
            duration_secs: Some(210),
            bitrate_kbps: Some(320),
            sample_rate_hz: Some(44_100),
            bit_depth: None,
        }
    }

    #[test]
    fn crud_reorder_and_atomic_persistence_roundtrip() {
        let dir = temp_dir("crud");
        let store_path = dir.join(PLAYLISTS_FILENAME);

        assert!(list_playlists_at_path(&store_path).unwrap().is_empty());

        let p1 = create_playlist_at_path(&store_path, "  Warm Up  ", Some("Début de set".into()))
            .expect("create p1");
        let p2 = create_playlist_at_path(&store_path, "Peak Time", None).expect("create p2");
        let p3 = create_playlist_at_path(&store_path, "Closing", None).expect("create p3");

        assert_eq!(p1.name, "Warm Up");
        assert_eq!(p1.order, 0);
        assert_eq!(p2.order, 1);
        assert_eq!(p3.order, 2);
        assert!(store_path.is_file());
        assert!(!store_path.with_extension("json.tmp").exists());

        // Rename
        let renamed = rename_playlist_at_path(
            &store_path,
            &p2.id,
            "Peak Time Club",
            Some("Énergie max".into()),
        )
        .expect("rename p2");
        assert_eq!(renamed.name, "Peak Time Club");
        assert_eq!(renamed.description.as_deref(), Some("Énergie max"));

        // Reject blank name
        assert!(rename_playlist_at_path(&store_path, &p2.id, "   ", None).is_err());

        // Reorder playlists: p3, p1, p2
        let reordered =
            reorder_playlists_at_path(&store_path, &[p3.id.clone(), p1.id.clone(), p2.id.clone()])
                .expect("reorder playlists");
        assert_eq!(
            reordered.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            vec![p3.id.as_str(), p1.id.as_str(), p2.id.as_str()]
        );
        assert_eq!(reordered[0].order, 0);
        assert_eq!(reordered[1].order, 1);
        assert_eq!(reordered[2].order, 2);

        // Reload from disk confirms persistence
        let reloaded = list_playlists_at_path(&store_path).expect("reload");
        assert_eq!(reloaded[0].name, "Closing");
        assert_eq!(reloaded[1].name, "Warm Up");
        assert_eq!(reloaded[2].name, "Peak Time Club");

        // Delete middle playlist and verify order re-normalized
        let after_delete = delete_playlist_at_path(&store_path, &p1.id).expect("delete p1");
        assert_eq!(after_delete.len(), 2);
        assert_eq!(after_delete[0].order, 0);
        assert_eq!(after_delete[1].order, 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn track_add_dedup_reorder_remove_and_inter_playlist_transfer() {
        let dir = temp_dir("tracks");
        let store_path = dir.join(PLAYLISTS_FILENAME);

        let src = create_playlist_at_path(&store_path, "Source", None).unwrap();
        let dst = create_playlist_at_path(&store_path, "Cible", None).unwrap();

        let t1 = sample_track_input("/music/a.mp3", "Artiste A", "Titre A", 180);
        let t2 = sample_track_input("/music/b.mp3", "Artiste B", "Titre B", 210);
        let t1_dup = sample_track_input("/music/a.mp3", "Artiste A", "Titre A", 180);

        let updated = add_tracks_to_playlist_at_path(&store_path, &src.id, vec![t1, t2, t1_dup])
            .expect("add tracks");
        assert_eq!(updated.tracks.len(), 2, "duplicate file path must be skipped");
        assert_eq!(updated.tracks[0].format, "MP3");

        let id1 = updated.tracks[0].id.clone();
        let id2 = updated.tracks[1].id.clone();

        // Reorder tracks inside playlist
        let reordered =
            reorder_playlist_tracks_at_path(&store_path, &src.id, &[id2.clone(), id1.clone()])
                .expect("reorder tracks");
        assert_eq!(reordered.tracks[0].title, "Titre B");
        assert_eq!(reordered.tracks[1].title, "Titre A");

        // Copy track from source to target
        let after_copy =
            transfer_track_between_playlists_at_path(&store_path, &src.id, &dst.id, &id1, true)
                .expect("copy track");
        let src_after_copy = after_copy.iter().find(|p| p.id == src.id).unwrap();
        let dst_after_copy = after_copy.iter().find(|p| p.id == dst.id).unwrap();
        assert_eq!(src_after_copy.tracks.len(), 2);
        assert_eq!(dst_after_copy.tracks.len(), 1);
        assert_ne!(dst_after_copy.tracks[0].id, id1);

        // Move track from source to target
        let after_move =
            transfer_track_between_playlists_at_path(&store_path, &src.id, &dst.id, &id2, false)
                .expect("move track");
        let src_after_move = after_move.iter().find(|p| p.id == src.id).unwrap();
        let dst_after_move = after_move.iter().find(|p| p.id == dst.id).unwrap();
        assert_eq!(src_after_move.tracks.len(), 1);
        assert_eq!(dst_after_move.tracks.len(), 2);

        // Remove remaining track from source
        let after_remove =
            remove_track_from_playlist_at_path(&store_path, &src.id, &id1).expect("remove");
        assert!(after_remove.tracks.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn exports_valid_m3u8_for_itunes_absolute_and_psp_relative_fat32() {
        let dir = temp_dir("m3u8");
        let store_path = dir.join(PLAYLISTS_FILENAME);
        let music_dir = dir.join("MUSIC");
        let playlists_dir = dir.join("PLAYLISTS");
        fs::create_dir_all(&music_dir).unwrap();
        fs::create_dir_all(&playlists_dir).unwrap();

        let track_a = music_dir.join("Été d'amour — Beyoncé.mp3");
        let track_b = music_dir.join("Cœur 🔥 Live.mp3");
        fs::write(&track_a, b"audio-a").unwrap();
        fs::write(&track_b, b"audio-b").unwrap();

        let pl = create_playlist_at_path(&store_path, "Été 2026 🔥", None).unwrap();
        add_tracks_to_playlist_at_path(
            &store_path,
            &pl.id,
            vec![
                sample_track_input(
                    &track_a.to_string_lossy(),
                    "Beyoncé",
                    "Été d'amour",
                    205,
                ),
                sample_track_input(&track_b.to_string_lossy(), "Artiste", "Cœur 🔥 Live", 190),
            ],
        )
        .unwrap();

        // 1. iTunes / Musique (absolute paths, UTF-8 accents)
        let itunes_res = export_playlists_m3u8_at_path(
            &store_path,
            &playlists_dir,
            Some(&pl.id),
            M3u8TargetMode::ItunesMusic,
        )
        .expect("export itunes m3u8");
        assert_eq!(itunes_res.exported_files.len(), 1);
        assert_eq!(itunes_res.track_count, 2);

        let itunes_content = fs::read_to_string(&itunes_res.exported_files[0]).unwrap();
        assert!(itunes_content.starts_with("#EXTM3U\n#PLAYLIST:Été 2026 🔥\n"));
        assert!(itunes_content.contains("#EXTINF:205,Beyoncé - Été d'amour\n"));
        assert!(itunes_content.contains(&track_a.to_string_lossy().to_string()));

        // 2. Sony PSP (relative POSIX paths, FAT32-cleaned filenames without emoji, no #PLAYLIST)
        let psp_res = export_playlists_m3u8_at_path(
            &store_path,
            &playlists_dir,
            None,
            M3u8TargetMode::PspRelative,
        )
        .expect("export psp m3u8");
        assert_eq!(psp_res.exported_files.len(), 1);
        let psp_filename = Path::new(&psp_res.exported_files[0])
            .file_name()
            .unwrap()
            .to_string_lossy();
        assert!(!psp_filename.contains('🔥'), "PSP filename must drop emojis");

        let psp_content = fs::read_to_string(&psp_res.exported_files[0]).unwrap();
        assert!(psp_content.starts_with("#EXTM3U\n"));
        assert!(!psp_content.contains("#PLAYLIST:"));
        assert!(!psp_content.contains('\\'), "PSP relative paths must never contain backslashes");
        assert!(psp_content.contains("../MUSIC/Été d'amour - Beyoncé.mp3\n"));
        assert!(psp_content.contains("../MUSIC/Cœur Live.mp3\n"));
        assert!(!psp_content.contains("Cœur 🔥 Live.mp3"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn hardens_m3u8_against_control_chars_and_windows_forbidden_playlist_names() {
        let dir = temp_dir("m3u8_harden");
        let store_path = dir.join(PLAYLISTS_FILENAME);
        let playlists_dir = dir.join("PLAYLISTS");

        let pl = create_playlist_at_path(
            &store_path,
            "L'Été: Best/Mix? *2026*\nInjected",
            Some("Description test".into()),
        )
        .unwrap();
        add_tracks_to_playlist_at_path(
            &store_path,
            &pl.id,
            vec![sample_track_input(
                r"\\?\C:\Music\Artist\01 Track.mp3",
                "Artiste\r\nFake",
                "Titre\tTest\0Clean",
                184,
            )],
        )
        .unwrap();

        let itunes_res = export_playlists_m3u8_at_path(
            &store_path,
            &playlists_dir,
            Some(&pl.id),
            M3u8TargetMode::ItunesMusic,
        )
        .expect("hardened itunes export");
        let file_name = Path::new(&itunes_res.exported_files[0])
            .file_name()
            .unwrap()
            .to_string_lossy();
        assert!(
            !file_name.contains([':', '/', '\\', '?', '*', '"', '<', '>', '|', '\n']),
            "forbidden char leaked in m3u8 filename: {file_name}"
        );
        let content = fs::read_to_string(&itunes_res.exported_files[0]).unwrap();
        assert!(content.contains("#PLAYLIST:L'Été: Best/Mix? *2026* Injected\n"));
        assert!(content.contains("#EXTINF:184,Artiste Fake - Titre Test Clean\n"));
        assert!(content.contains("C:\\Music\\Artist\\01 Track.mp3\n"));
        assert!(!content.contains('\r'));
        assert!(!content.contains('\0'));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn updates_playlist_details_and_manages_custom_cover_lifecycle() {
        let dir = temp_dir("cover_edit");
        fs::create_dir_all(&dir).unwrap();
        let store_path = dir.join(PLAYLISTS_FILENAME);
        let img_path = dir.join("custom_cover.jpg");
        let bad_path = dir.join("not_an_image.txt");

        // Minimal baseline JPEG SOI + SOF0 + EOI valid bytes (or real ffmpeg PNG if available)
        if let Some(ffmpeg_bin) = crate::ffmpeg::resolve_ffmpeg_binary() {
            let status = crate::process_util::std_command(&ffmpeg_bin)
                .args([
                    "-y", "-v", "error", "-f", "lavfi", "-i", "color=c=#38bdf8:s=320x200",
                    "-frames:v", "1",
                ])
                .arg(&img_path)
                .status()
                .expect("generate cover jpg");
            assert!(status.success());
        } else {
            fs::write(&img_path, [0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x02, 0xFF, 0xD9]).unwrap();
        }
        fs::write(&bad_path, b"hello").unwrap();

        let pl = create_playlist_at_path(&store_path, "Initial", Some("Old desc".into())).unwrap();

        // Update name & description (and allow clearing description)
        let edited = update_playlist_details_at_path(
            &store_path,
            &pl.id,
            "Mon Mix Été",
            Some("Sélection solaire pour le coucher du soleil".into()),
        )
        .expect("update details");
        assert_eq!(edited.name, "Mon Mix Été");
        assert_eq!(
            edited.description.as_deref(),
            Some("Sélection solaire pour le coucher du soleil")
        );

        let cleared_desc =
            update_playlist_details_at_path(&store_path, &pl.id, "Mon Mix Été", Some("  ".into()))
                .expect("clear desc");
        assert_eq!(cleared_desc.description, None);

        // Reject invalid extension
        assert!(set_playlist_cover_at_path(&store_path, &pl.id, &bad_path).is_err());

        // Set custom cover
        let with_cover = set_playlist_cover_at_path(&store_path, &pl.id, &img_path)
            .expect("set playlist cover");
        let saved_cover = with_cover
            .cover_path
            .as_deref()
            .expect("cover_path expected");
        assert!(Path::new(saved_cover).is_file());
        assert!(saved_cover.contains(PLAYLIST_COVERS_SUBDIR));

        // Clear custom cover removes file on disk
        let cleared_cover =
            clear_playlist_cover_at_path(&store_path, &pl.id).expect("clear cover");
        assert_eq!(cleared_cover.cover_path, None);
        assert!(
            !Path::new(saved_cover).exists(),
            "old cover file must be cleaned up on clear"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn exports_library_index_json_and_csv_with_stable_numeric_ids() {
        let dir = temp_dir("index");
        let tracks = vec![
            sample_library_track(
                "/export/Daft Punk - Get Lucky.mp3",
                "Daft Punk",
                "Get Lucky",
                "Random Access Memories",
            ),
            sample_library_track(
                "/export/Justice - D.A.N.C.E..mp3",
                "Justice",
                "D.A.N.C.E., \"Live\"",
                "Cross",
            ),
        ];

        // Deterministic ID check
        let id_first = compute_stable_track_id(&tracks[0].source_path);
        let id_second = compute_stable_track_id(&tracks[0].source_path);
        assert_eq!(id_first, id_second);
        assert!(id_first > 0);
        assert!(id_first <= STABLE_ID_MASK);

        let json_res =
            export_library_index_to_dir(&tracks, &dir, LibraryIndexFormat::Json).expect("json");
        assert_eq!(json_res.entry_count, 2);
        let parsed: Vec<LibraryIndexEntry> =
            serde_json::from_str(&fs::read_to_string(&json_res.file_path).unwrap()).unwrap();
        assert_eq!(parsed[0].id, id_first);
        assert_eq!(parsed[0].artist, "Daft Punk");
        assert_eq!(parsed[0].bpm, Some(126));
        assert_eq!(parsed[0].key, "8A");

        let csv_res =
            export_library_index_to_dir(&tracks, &dir, LibraryIndexFormat::Csv).expect("csv");
        assert_eq!(csv_res.entry_count, 2);
        let csv_content = fs::read_to_string(&csv_res.file_path).unwrap();
        assert!(csv_content.starts_with("id,artist,album_artist,title,album,genre,year,bpm,key,path\n"));
        assert!(csv_content.contains("\"D.A.N.C.E., \"\"Live\"\"\""));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn isolated_temp_pipeline_tags_audio_edits_cover_and_exports_m3u8_both_modes() {
        let Some(ffmpeg_bin) = crate::ffmpeg::resolve_ffmpeg_binary() else {
            return;
        };

        let dir = temp_dir("e2e_audio_m3u8");
        let music_dir = dir.join("MUSIC").join("Lady Gaga").join("ARTPOP");
        let playlist_dir = dir.join("PLAYLIST");
        let itunes_dir = dir.join("ITUNES_OUT");
        let store_path = dir.join(PLAYLISTS_FILENAME);
        fs::create_dir_all(&music_dir).unwrap();
        fs::create_dir_all(&playlist_dir).unwrap();
        fs::create_dir_all(&itunes_dir).unwrap();

        let mp3_one = music_dir.join("01 Do What U Want.mp3");
        let mp3_two = music_dir.join("02 Applause.mp3");
        let cover_png = dir.join("cover_src.png");

        // 1. Générer 2 mini MP3 temporaires + 1 mini PNG temporaire
        for (idx, path) in [&mp3_one, &mp3_two].iter().enumerate() {
            let freq = if idx == 0 { 440 } else { 528 };
            let status = crate::process_util::std_command(&ffmpeg_bin)
                .args([
                    "-y",
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    &format!("sine=frequency={freq}:duration=1"),
                    "-c:a",
                    "libmp3lame",
                    "-b:a",
                    "128k",
                ])
                .arg(path)
                .status()
                .expect("generate temp mp3");
            assert!(status.success(), "ffmpeg failed generating temp mp3");
        }

        let img_status = crate::process_util::std_command(&ffmpeg_bin)
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=#0a84ff:s=240x160",
                "-frames:v",
                "1",
            ])
            .arg(&cover_png)
            .status()
            .expect("generate temp png");
        assert!(img_status.success(), "ffmpeg failed generating temp png");

        // 2. Taguer proprement les 2 fichiers et relire leurs tags sur disque
        let meta_one = TrackMetadata {
            title: "Do What U Want".to_string(),
            artist: "Lady Gaga".to_string(),
            album_artist: "Lady Gaga".to_string(),
            album: "ARTPOP".to_string(),
            track_number: Some(1),
            track_total: Some(15),
            disc_number: Some(1),
            disc_total: Some(1),
            year: Some(2013),
            genre: Some("Pop".to_string()),
            artwork_url: None,
            is_compilation: false,
            source: Some(MetadataSource::AppleMusic),
            lyrics: None,
            synced_lyrics: None,
            bpm: Some(98),
            initial_key: Some("6A".to_string()),
        };
        let meta_two = TrackMetadata {
            title: "Applause".to_string(),
            track_number: Some(2),
            bpm: Some(140),
            ..meta_one.clone()
        };
        crate::tagger::write_clean_tags(&mp3_one, &meta_one, None).expect("write tags 1");
        crate::tagger::write_clean_tags(&mp3_two, &meta_two, None).expect("write tags 2");

        let read_one = crate::tagger::read_existing_tags(&mp3_one).expect("read tags 1");
        assert_eq!(read_one.artist.as_deref(), Some("Lady Gaga"));
        assert_eq!(read_one.title.as_deref(), Some("Do What U Want"));
        assert_eq!(read_one.album.as_deref(), Some("ARTPOP"));
        assert_eq!(read_one.genre.as_deref(), Some("Pop"));

        // 3. Créer la playlist, ajouter les 2 pistes, éditer nom/description + cover custom
        let pl = create_playlist_at_path(&store_path, "Brouillon", None).expect("create");
        let t1 = sample_track_input(
            &mp3_one.to_string_lossy(),
            "Lady Gaga",
            "Do What U Want",
            1,
        );
        let t2 = sample_track_input(&mp3_two.to_string_lossy(), "Lady Gaga", "Applause", 1);
        add_tracks_to_playlist_at_path(&store_path, &pl.id, vec![t1, t2]).expect("add tracks");
        let edited = update_playlist_details_at_path(
            &store_path,
            &pl.id,
            "Soirée d'Été : Pop",
            Some("Sélection Pop validée en bac à sable".into()),
        )
        .expect("edit details");
        assert_eq!(edited.name, "Soirée d'Été : Pop");
        assert_eq!(
            edited.description.as_deref(),
            Some("Sélection Pop validée en bac à sable")
        );

        let with_cover = set_playlist_cover_at_path(&store_path, &pl.id, &cover_png)
            .expect("set custom cover");
        let cover_saved = with_cover.cover_path.as_deref().expect("cover saved");
        assert!(Path::new(cover_saved).is_file());
        assert!(cover_saved.ends_with(".jpg"));

        // 4. Export .m3u8 mode iTunes / Musique + mode Sony PSP / Relatif
        let itunes_res = export_playlists_m3u8_at_path(
            &store_path,
            &itunes_dir,
            Some(&pl.id),
            M3u8TargetMode::ItunesMusic,
        )
        .expect("export itunes m3u8");
        assert_eq!(itunes_res.track_count, 2);
        assert_eq!(itunes_res.exported_files.len(), 1);
        let itunes_text =
            fs::read_to_string(&itunes_res.exported_files[0]).expect("read itunes m3u8");
        assert!(itunes_text.starts_with("#EXTM3U\n"));
        assert!(itunes_text.contains("#PLAYLIST:Soirée d'Été : Pop\n"));
        assert!(itunes_text.contains("#EXTINF:1,Lady Gaga - Do What U Want\n"));
        assert!(itunes_text.contains("#EXTINF:1,Lady Gaga - Applause\n"));
        assert!(!itunes_text.contains('\r'));

        let psp_res = export_playlists_m3u8_at_path(
            &store_path,
            &playlist_dir,
            Some(&pl.id),
            M3u8TargetMode::PspRelative,
        )
        .expect("export psp m3u8");
        assert_eq!(psp_res.track_count, 2);
        assert_eq!(psp_res.exported_files.len(), 1);
        let psp_text = fs::read_to_string(&psp_res.exported_files[0]).expect("read psp m3u8");
        assert!(psp_text.starts_with("#EXTM3U\n"));
        assert!(!psp_text.contains("#PLAYLIST:"));
        assert!(psp_text.contains("#EXTINF:1,Lady Gaga - Do What U Want\n"));
        assert!(psp_text.contains("../MUSIC/Lady Gaga/ARTPOP/01 Do What U Want.mp3\n"));
        assert!(psp_text.contains("../MUSIC/Lady Gaga/ARTPOP/02 Applause.mp3\n"));
        assert!(!psp_text.contains('\\'), "PSP M3U8 must never contain backslashes");
        assert!(!psp_text.contains('\r'));

        // 5. Nettoyage complet du bac à sable temporaire
        fs::remove_dir_all(&dir).expect("cleanup temp dir");
        assert!(!dir.exists());
    }
}
