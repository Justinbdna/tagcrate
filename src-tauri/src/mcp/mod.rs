//! Serveur MCP (Model Context Protocol) natif intégré en Streamable HTTP local (`127.0.0.1`).
//!
//! Sécurité & cycle de vie (Issue #70) :
//! - Désactivé par défaut au démarrage (zéro port ouvert sans activation explicite).
//! - Écoute strictement sur `127.0.0.1` (jamais `0.0.0.0`).
//! - Validation stricte des en-têtes `Host` et `Origin` contre le DNS rebinding.
//! - Gestion de sessions (`Mcp-Session-Id`) avec révocation immédiate (`disconnect_mcp_client`).
//! - Garde-fous anti-hallucination : toutes les mutations de playlists passent exclusivement
//!   par des IDs numériques `u32` (`1..N`) validés dans l'index bibliothèque courant.
//! - Aucune action destructive exposée (aucune suppression de fichier ni de playlist).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::{Mutex as AsyncMutex, oneshot};

use crate::models::{AudioTrackItem, ExistingTrackTags};
use crate::playlists::{
    self, Playlist, PlaylistTrackInput, add_tracks_to_playlist_at_path, create_playlist_at_path,
    generate_uuid_v4, list_playlists_at_path, reorder_playlist_tracks_at_path,
};
use crate::tagger;
use crate::tagger::rules::{build_search_query, normalize_genre_to_english};

pub const DEFAULT_MCP_PORT: u16 = 47832;
pub const MCP_PROTOCOL_VERSION: &str = "2025-03-26";
pub const MCP_SESSION_HEADER: &str = "mcp-session-id";
pub const MCP_STATUS_CHANGED_EVENT: &str = "mcp-status-changed";
pub const PLAYLISTS_UPDATED_EVENT: &str = "playlists-updated";
const LYRICS_EXCERPT_MAX_CHARS: usize = 600;

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn normalize_path_key(raw: &str) -> String {
    let trimmed = raw.trim().replace('\\', "/");
    if cfg!(target_os = "windows") {
        trimmed.to_lowercase()
    } else {
        trimmed
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct McpClientInfo {
    pub session_id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub connected_at: u64,
    pub last_seen_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct McpServerStatus {
    pub active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    pub clients: Vec<McpClientInfo>,
    pub indexed_track_count: usize,
    pub config_snippet: String,
    pub standard_config_snippet: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistsUpdatedEvent {
    pub reason: String,
    pub playlist_id: String,
}

#[derive(Debug, Clone)]
pub enum McpBackendEvent {
    StatusChanged(McpServerStatus),
    PlaylistsUpdated(PlaylistsUpdatedEvent),
}

pub type McpEventSink = Arc<dyn Fn(McpBackendEvent) + Send + Sync>;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct McpIndexedTrack {
    pub(crate) id: u32,
    pub(crate) artist: String,
    pub(crate) album_artist: String,
    pub(crate) title: String,
    pub(crate) album: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) genre: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) year: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) bpm: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) duration_secs: Option<u64>,
    pub(crate) format: String,
    pub(crate) file_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) lyrics_excerpt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) artwork_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) local_artwork_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) embedded_artwork_path: Option<String>,
}

impl McpIndexedTrack {
    fn to_summary_json(&self) -> Value {
        json!({
            "id": self.id,
            "artist": self.artist,
            "albumArtist": self.album_artist,
            "title": self.title,
            "album": self.album,
            "genre": self.genre,
            "year": self.year,
            "bpm": self.bpm,
            "key": self.key,
            "durationSecs": self.duration_secs,
            "format": self.format,
        })
    }

    fn to_detail_json(&self) -> Value {
        json!({
            "id": self.id,
            "artist": self.artist,
            "albumArtist": self.album_artist,
            "title": self.title,
            "album": self.album,
            "genre": self.genre,
            "year": self.year,
            "bpm": self.bpm,
            "key": self.key,
            "durationSecs": self.duration_secs,
            "format": self.format,
            "filePath": self.file_path,
            "hasLyrics": self.lyrics_excerpt.is_some(),
            "lyricsExcerpt": self.lyrics_excerpt,
        })
    }

    fn to_playlist_track_input(&self) -> PlaylistTrackInput {
        PlaylistTrackInput {
            file_path: self.file_path.clone(),
            title: self.title.clone(),
            artist: self.artist.clone(),
            album: self.album.clone(),
            duration_secs: self.duration_secs,
            format: self.format.clone(),
            bpm: self.bpm,
            initial_key: self.key.clone(),
            artwork_url: self.artwork_url.clone(),
            local_artwork_path: self.local_artwork_path.clone(),
            embedded_artwork_path: self.embedded_artwork_path.clone(),
        }
    }
}

#[derive(Default)]
struct LibrarySnapshotStore {
    next_id: u32,
    path_to_id: HashMap<String, u32>,
    tracks_by_id: BTreeMap<u32, McpIndexedTrack>,
    disk_tags_cache: HashMap<String, ExistingTrackTags>,
}

fn non_empty_trimmed(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn truncate_lyrics_excerpt(raw: &str) -> String {
    let count = raw.chars().count();
    if count <= LYRICS_EXCERPT_MAX_CHARS {
        raw.to_string()
    } else {
        let truncated: String = raw.chars().take(LYRICS_EXCERPT_MAX_CHARS).collect();
        format!("{}…", truncated.trim_end())
    }
}

impl LibrarySnapshotStore {
    fn read_cached_disk_tags(&mut self, key: &str, file_path: &str) -> ExistingTrackTags {
        if let Some(cached) = self.disk_tags_cache.get(key) {
            return cached.clone();
        }
        let path = Path::new(file_path);
        let tags = if path.is_file() {
            tagger::read_existing_tags(path).unwrap_or_default()
        } else {
            ExistingTrackTags::default()
        };
        self.disk_tags_cache.insert(key.to_string(), tags.clone());
        tags
    }

    fn sync(&mut self, tracks: &[AudioTrackItem]) -> usize {
        if self.next_id == 0 {
            self.next_id = 1;
        }
        let mut next_map = BTreeMap::new();
        for track in tracks {
            let file_path = track
                .exported_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(track.source_path.trim())
                .to_string();
            if file_path.is_empty() {
                continue;
            }
            let key = normalize_path_key(&file_path);
            let id = match self.path_to_id.get(&key).copied() {
                Some(existing_id) => existing_id,
                None => {
                    let assigned = self.next_id;
                    self.next_id = self.next_id.saturating_add(1).max(1);
                    self.path_to_id.insert(key.clone(), assigned);
                    assigned
                }
            };

            let meta = track.metadata.as_ref();
            // Avant identification en ligne (metadata == None) ou si des champs manquent,
            // lire les tags existants du fichier (mis en cache par chemin) et parser le nom de fichier.
            let needs_disk_fallback = meta.is_none()
                || meta.is_some_and(|m| {
                    m.artist.trim().is_empty()
                        || m.title.trim().is_empty()
                        || m.genre.is_none()
                        || m.year.is_none()
                        || m.bpm.is_none()
                        || m.initial_key.is_none()
                        || (m.lyrics.is_none() && m.synced_lyrics.is_none())
                });
            let existing = if needs_disk_fallback {
                self.read_cached_disk_tags(&key, &file_path)
            } else {
                ExistingTrackTags::default()
            };
            let parsed = build_search_query(Path::new(&file_path), &existing);

            let fallback_title = Path::new(&track.file_name)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&track.file_name)
                .to_string();

            let artist = non_empty_trimmed(meta.map(|m| m.artist.as_str()))
                .or_else(|| non_empty_trimmed(existing.artist.as_deref()))
                .or_else(|| non_empty_trimmed(existing.album_artist.as_deref()))
                .or_else(|| non_empty_trimmed(parsed.artist_hint.as_deref()))
                .unwrap_or_else(|| "Artiste inconnu".to_string());

            let album_artist = non_empty_trimmed(meta.map(|m| m.album_artist.as_str()))
                .or_else(|| non_empty_trimmed(existing.album_artist.as_deref()))
                .unwrap_or_else(|| artist.clone());

            let title = non_empty_trimmed(meta.map(|m| m.title.as_str()))
                .or_else(|| non_empty_trimmed(existing.title.as_deref()))
                .or_else(|| non_empty_trimmed(Some(parsed.title_hint.as_str())))
                .unwrap_or(fallback_title);

            let album = non_empty_trimmed(meta.map(|m| m.album.as_str()))
                .or_else(|| non_empty_trimmed(existing.album.as_deref()))
                .or_else(|| non_empty_trimmed(parsed.album_hint.as_deref()))
                .unwrap_or_default();

            let genre = non_empty_trimmed(meta.and_then(|m| m.genre.as_deref()))
                .or_else(|| {
                    non_empty_trimmed(existing.genre.as_deref())
                        .map(|g| normalize_genre_to_english(&g))
                        .filter(|g| !g.is_empty())
                });

            let year = meta.and_then(|m| m.year).or(existing.year);
            let bpm = meta
                .and_then(|m| m.bpm)
                .filter(|&b| b > 0)
                .or_else(|| existing.bpm.filter(|&b| b > 0));
            let musical_key = non_empty_trimmed(meta.and_then(|m| m.initial_key.as_deref()))
                .or_else(|| non_empty_trimmed(existing.initial_key.as_deref()));

            let lyrics_excerpt = non_empty_trimmed(
                meta.and_then(|m| m.lyrics.as_deref().or(m.synced_lyrics.as_deref())),
            )
            .or_else(|| {
                non_empty_trimmed(existing.lyrics.as_deref().or(existing.synced_lyrics.as_deref()))
            })
            .map(|raw| truncate_lyrics_excerpt(&raw));

            let embedded_artwork_path = track
                .embedded_artwork_path
                .clone()
                .or(existing.embedded_artwork_path);

            let indexed = McpIndexedTrack {
                id,
                artist,
                album_artist,
                title,
                album,
                genre,
                year,
                bpm,
                key: musical_key,
                duration_secs: track.duration_secs.filter(|&d| d > 0),
                format: track.extension.trim().to_ascii_uppercase(),
                file_path,
                lyrics_excerpt,
                artwork_url: meta.and_then(|m| m.artwork_url.clone()),
                local_artwork_path: track.local_artwork_path.clone(),
                embedded_artwork_path,
            };

            next_map.insert(id, indexed);
        }
        self.tracks_by_id = next_map;
        self.tracks_by_id.len()
    }
}

#[derive(Default)]
struct SessionsStore {
    active: HashMap<String, McpClientInfo>,
    revoked: HashSet<String>,
}

struct RunningServerHandle {
    port: u16,
    shutdown_tx: Option<oneshot::Sender<()>>,
    join_handle: tokio::task::JoinHandle<()>,
}

struct McpSharedCore {
    playlists_path: Mutex<Option<PathBuf>>,
    event_sink: Mutex<Option<McpEventSink>>,
    snapshot: Mutex<LibrarySnapshotStore>,
    sessions: Mutex<SessionsStore>,
    active_port: Mutex<Option<u16>>,
}

impl McpSharedCore {
    fn new(playlists_path: Option<PathBuf>) -> Self {
        Self {
            playlists_path: Mutex::new(playlists_path),
            event_sink: Mutex::new(None),
            snapshot: Mutex::new(LibrarySnapshotStore::default()),
            sessions: Mutex::new(SessionsStore::default()),
            active_port: Mutex::new(None),
        }
    }

    fn resolve_playlists_path(&self) -> PathBuf {
        if let Ok(guard) = self.playlists_path.lock()
            && let Some(path) = guard.as_ref()
        {
            return path.clone();
        }
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(playlists::PLAYLISTS_FILENAME)
    }

    fn build_status(&self) -> McpServerStatus {
        let port = *self
            .active_port
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let active = port.is_some();
        let display_port = port.unwrap_or(DEFAULT_MCP_PORT);
        let url = port.map(|p| format!("http://127.0.0.1:{p}/mcp"));
        let config_snippet = build_antigravity_config_snippet(display_port);
        let standard_config_snippet = build_standard_mcp_config_snippet(display_port);

        let mut clients: Vec<McpClientInfo> = self
            .sessions
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .active
            .values()
            .cloned()
            .collect();
        clients.sort_by_key(|c| std::cmp::Reverse(c.last_seen_at));

        let indexed_track_count = self
            .snapshot
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .tracks_by_id
            .len();

        McpServerStatus {
            active,
            port,
            url,
            clients,
            indexed_track_count,
            config_snippet,
            standard_config_snippet,
        }
    }

    fn emit_status_changed(&self) {
        let status = self.build_status();
        let sink = self
            .event_sink
            .lock()
            .ok()
            .and_then(|guard| guard.clone());
        if let Some(emit) = sink {
            emit(McpBackendEvent::StatusChanged(status));
        }
    }

    fn emit_playlists_updated(&self, reason: &str, playlist_id: &str) {
        let payload = PlaylistsUpdatedEvent {
            reason: reason.to_string(),
            playlist_id: playlist_id.to_string(),
        };
        let sink = self
            .event_sink
            .lock()
            .ok()
            .and_then(|guard| guard.clone());
        if let Some(emit) = sink {
            emit(McpBackendEvent::PlaylistsUpdated(payload));
        }
    }
}

/// État managé Tauri contrôlant le serveur MCP local (désactivé par défaut).
pub struct McpRuntimeState {
    core: Arc<McpSharedCore>,
    server: AsyncMutex<Option<RunningServerHandle>>,
}

impl Default for McpRuntimeState {
    fn default() -> Self {
        Self::new(None)
    }
}

impl McpRuntimeState {
    pub fn new(playlists_path: Option<PathBuf>) -> Self {
        Self {
            core: Arc::new(McpSharedCore::new(playlists_path)),
            server: AsyncMutex::new(None),
        }
    }

    pub fn set_playlists_path(&self, path: PathBuf) {
        if let Ok(mut guard) = self.core.playlists_path.lock() {
            *guard = Some(path);
        }
    }

    pub fn set_event_sink(&self, sink: McpEventSink) {
        if let Ok(mut guard) = self.core.event_sink.lock() {
            *guard = Some(sink);
        }
    }

    pub fn sync_library_snapshot(&self, tracks: &[AudioTrackItem]) -> usize {
        let count = {
            let mut snap = self
                .core
                .snapshot
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            snap.sync(tracks)
        };
        self.core.emit_status_changed();
        count
    }

    pub async fn sync_library_snapshot_async(&self, tracks: Vec<AudioTrackItem>) -> usize {
        let core = Arc::clone(&self.core);
        tokio::task::spawn_blocking(move || {
            let count = {
                let mut snap = core.snapshot.lock().unwrap_or_else(|p| p.into_inner());
                snap.sync(&tracks)
            };
            core.emit_status_changed();
            count
        })
        .await
        .unwrap_or(0)
    }

    pub(crate) fn snapshot_tracks(&self) -> Vec<McpIndexedTrack> {
        let snap = self
            .core
            .snapshot
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        snap.tracks_by_id.values().cloned().collect()
    }

    pub fn get_status(&self) -> McpServerStatus {
        self.core.build_status()
    }

    pub fn disconnect_client(&self, session_id: &str) -> Result<McpServerStatus, String> {
        let cleaned = session_id.trim();
        if cleaned.is_empty() {
            return Err("Identifiant de session MCP vide.".to_string());
        }
        {
            let mut sessions = self
                .core
                .sessions
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            sessions.active.remove(cleaned);
            sessions.revoked.insert(cleaned.to_string());
        }
        self.core.emit_status_changed();
        Ok(self.core.build_status())
    }

    pub async fn start_server(&self, requested_port: Option<u16>) -> Result<McpServerStatus, String> {
        let mut guard = self.server.lock().await;
        if guard.is_some() {
            return Ok(self.core.build_status());
        }

        let desired_port = requested_port.unwrap_or(DEFAULT_MCP_PORT);
        let listener = match bind_loopback_listener(desired_port).await {
            Ok(l) => l,
            Err(_) if requested_port.is_none() => bind_loopback_listener(0).await?,
            Err(err) => return Err(err),
        };

        let bound_port = listener
            .local_addr()
            .map_err(|err| format!("Impossible de lire le port local MCP : {err}"))?
            .port();

        let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
        let router = build_mcp_router(Arc::clone(&self.core));

        {
            let mut port_guard = self
                .core
                .active_port
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            *port_guard = Some(bound_port);
        }

        let core_for_task = Arc::clone(&self.core);
        let join_handle = tokio::spawn(async move {
            let server = axum::serve(listener, router).with_graceful_shutdown(async move {
                let _ = shutdown_rx.await;
            });
            let _ = server.await;
            {
                let mut port_guard = core_for_task
                    .active_port
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                *port_guard = None;
            }
            core_for_task.emit_status_changed();
        });

        *guard = Some(RunningServerHandle {
            port: bound_port,
            shutdown_tx: Some(shutdown_tx),
            join_handle,
        });
        drop(guard);

        self.core.emit_status_changed();
        Ok(self.core.build_status())
    }

    pub async fn stop_server(&self) -> Result<McpServerStatus, String> {
        let handle = {
            let mut guard = self.server.lock().await;
            guard.take()
        };

        if let Some(mut running) = handle {
            let _ = running.port;
            if let Some(tx) = running.shutdown_tx.take() {
                let _ = tx.send(());
            }
            let _ = running.join_handle.await;
        }

        {
            let mut port_guard = self
                .core
                .active_port
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            *port_guard = None;
        }
        {
            let mut sessions = self
                .core
                .sessions
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            for id in sessions.active.keys().cloned().collect::<Vec<_>>() {
                sessions.revoked.insert(id);
            }
            sessions.active.clear();
        }

        self.core.emit_status_changed();
        Ok(self.core.build_status())
    }
}

async fn bind_loopback_listener(port: u16) -> Result<TcpListener, String> {
    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
    TcpListener::bind(addr).await.map_err(|err| {
        format!(
            "Impossible de démarrer le serveur MCP sur 127.0.0.1:{port} : {err}"
        )
    })
}

pub fn build_antigravity_config_snippet(port: u16) -> String {
    serde_json::to_string_pretty(&json!({
        "mcpServers": {
            "tagcrate": {
                "serverUrl": format!("http://127.0.0.1:{port}/mcp")
            }
        }
    }))
    .unwrap_or_default()
}

pub fn build_standard_mcp_config_snippet(port: u16) -> String {
    serde_json::to_string_pretty(&json!({
        "mcpServers": {
            "tagcrate": {
                "url": format!("http://127.0.0.1:{port}/mcp")
            }
        }
    }))
    .unwrap_or_default()
}

fn is_allowed_host_header(host: &str) -> bool {
    let trimmed = host.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return false;
    }
    let host_without_port = if let Some(rest) = trimmed.strip_prefix('[') {
        match rest.split_once(']') {
            Some((ipv6, _)) => ipv6,
            None => return false,
        }
    } else {
        trimmed.split(':').next().unwrap_or("")
    };
    matches!(host_without_port, "127.0.0.1" | "localhost" | "::1")
}

fn is_allowed_origin_header(origin: &str) -> bool {
    let trimmed = origin.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return true;
    }
    if trimmed == "tauri://localhost" || trimmed == "http://tauri.localhost" {
        return true;
    }
    let Some(without_scheme) = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))
    else {
        return false;
    };
    let authority = without_scheme.split('/').next().unwrap_or("");
    is_allowed_host_header(authority)
}

fn validate_local_request_headers(headers: &HeaderMap) -> Option<Response> {
    if let Some(host_val) = headers.get("host") {
        let host_str = host_val.to_str().unwrap_or("");
        if !is_allowed_host_header(host_str) {
            return Some(
                (
                    StatusCode::FORBIDDEN,
                    axum::Json(json!({
                        "jsonrpc": "2.0",
                        "id": null,
                        "error": {
                            "code": -32003,
                            "message": "En-tête Host refusé (accès strictement local 127.0.0.1)."
                        }
                    })),
                )
                    .into_response(),
            );
        }
    }

    if let Some(origin_val) = headers.get("origin") {
        let origin_str = origin_val.to_str().unwrap_or("");
        if !is_allowed_origin_header(origin_str) {
            return Some(
                (
                    StatusCode::FORBIDDEN,
                    axum::Json(json!({
                        "jsonrpc": "2.0",
                        "id": null,
                        "error": {
                            "code": -32003,
                            "message": "En-tête Origin refusé (protection DNS rebinding)."
                        }
                    })),
                )
                    .into_response(),
            );
        }
    }

    None
}

fn build_mcp_router(core: Arc<McpSharedCore>) -> Router {
    Router::new()
        .route("/mcp", post(handle_mcp_post).delete(handle_mcp_delete))
        .with_state(core)
}

#[derive(Debug, Deserialize)]
struct JsonRpcRequest {
    jsonrpc: Option<String>,
    #[serde(default)]
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

fn jsonrpc_ok(id: Value, result: Value) -> Response {
    (
        StatusCode::OK,
        axum::Json(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": result,
        })),
    )
        .into_response()
}

fn jsonrpc_err(status: StatusCode, id: Value, code: i32, message: impl Into<String>) -> Response {
    (
        status,
        axum::Json(json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {
                "code": code,
                "message": message.into(),
            }
        })),
    )
        .into_response()
}

fn extract_session_header(headers: &HeaderMap) -> Option<String> {
    headers
        .get(MCP_SESSION_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn validate_and_touch_session(core: &McpSharedCore, headers: &HeaderMap) -> Result<String, String> {
    let Some(session_id) = extract_session_header(headers) else {
        return Err("En-tête Mcp-Session-Id manquant. Effectuez d'abord initialize.".to_string());
    };
    let mut sessions = core.sessions.lock().unwrap_or_else(|p| p.into_inner());
    if sessions.revoked.contains(&session_id) {
        return Err("Session MCP révoquée par l'utilisateur.".to_string());
    }
    let Some(client) = sessions.active.get_mut(&session_id) else {
        return Err("Session MCP inconnue ou expirée.".to_string());
    };
    client.last_seen_at = now_epoch_ms();
    Ok(session_id)
}

async fn handle_mcp_delete(
    State(core): State<Arc<McpSharedCore>>,
    headers: HeaderMap,
) -> Response {
    if let Some(resp) = validate_local_request_headers(&headers) {
        return resp;
    }
    let Some(session_id) = extract_session_header(&headers) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let removed = {
        let mut sessions = core.sessions.lock().unwrap_or_else(|p| p.into_inner());
        sessions.revoked.insert(session_id.clone());
        sessions.active.remove(&session_id).is_some()
    };
    if removed {
        core.emit_status_changed();
        StatusCode::OK.into_response()
    } else {
        StatusCode::NOT_FOUND.into_response()
    }
}

async fn handle_mcp_post(
    State(core): State<Arc<McpSharedCore>>,
    headers: HeaderMap,
    axum::Json(req): axum::Json<JsonRpcRequest>,
) -> Response {
    if let Some(resp) = validate_local_request_headers(&headers) {
        return resp;
    }

    let id = req.id.clone().unwrap_or(Value::Null);
    if req.jsonrpc.as_deref() != Some("2.0") {
        return jsonrpc_err(
            StatusCode::BAD_REQUEST,
            id,
            -32600,
            "Champ jsonrpc doit valoir \"2.0\".",
        );
    }

    match req.method.as_str() {
        "initialize" => handle_initialize(&core, id, &req.params),
        "notifications/initialized" => {
            if let Err(msg) = validate_and_touch_session(&core, &headers) {
                return jsonrpc_err(StatusCode::UNAUTHORIZED, id, -32001, msg);
            }
            core.emit_status_changed();
            Response::builder()
                .status(StatusCode::ACCEPTED)
                .body(Body::empty())
                .unwrap_or_else(|_| StatusCode::ACCEPTED.into_response())
        }
        "ping" => {
            if let Err(msg) = validate_and_touch_session(&core, &headers) {
                return jsonrpc_err(StatusCode::UNAUTHORIZED, id, -32001, msg);
            }
            jsonrpc_ok(id, json!({}))
        }
        "tools/list" => {
            if let Err(msg) = validate_and_touch_session(&core, &headers) {
                return jsonrpc_err(StatusCode::UNAUTHORIZED, id, -32001, msg);
            }
            jsonrpc_ok(id, json!({ "tools": build_tools_catalog() }))
        }
        "tools/call" => {
            if let Err(msg) = validate_and_touch_session(&core, &headers) {
                return jsonrpc_err(StatusCode::UNAUTHORIZED, id, -32001, msg);
            }
            handle_tool_call(&core, id, &req.params)
        }
        other => jsonrpc_err(
            StatusCode::OK,
            id,
            -32601,
            format!("Méthode MCP non supportée : {other}"),
        ),
    }
}

fn handle_initialize(core: &McpSharedCore, id: Value, params: &Value) -> Response {
    let client_name = params
        .get("clientInfo")
        .and_then(|c| c.get("name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Agent MCP")
        .to_string();
    let client_version = params
        .get("clientInfo")
        .and_then(|c| c.get("version"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let requested_protocol = params
        .get("protocolVersion")
        .and_then(Value::as_str)
        .unwrap_or(MCP_PROTOCOL_VERSION);
    let negotiated_protocol = match requested_protocol {
        "2024-11-05" | "2025-03-26" | "2025-06-18" => requested_protocol,
        _ => MCP_PROTOCOL_VERSION,
    };

    let session_id = generate_uuid_v4();
    let now = now_epoch_ms();
    {
        let mut sessions = core.sessions.lock().unwrap_or_else(|p| p.into_inner());
        sessions.active.insert(
            session_id.clone(),
            McpClientInfo {
                session_id: session_id.clone(),
                name: client_name,
                version: client_version,
                connected_at: now,
                last_seen_at: now,
            },
        );
    }
    core.emit_status_changed();

    let mut resp = jsonrpc_ok(
        id,
        json!({
            "protocolVersion": negotiated_protocol,
            "capabilities": {
                "tools": {
                    "listChanged": false
                }
            },
            "serverInfo": {
                "name": "TagCrate",
                "version": env!("CARGO_PKG_VERSION")
            }
        }),
    );
    if let Ok(header_val) = HeaderValue::from_str(&session_id) {
        resp.headers_mut().insert(MCP_SESSION_HEADER, header_val);
    }
    resp
}

fn build_tools_catalog() -> Value {
    json!([
        {
            "name": "list_library_tracks",
            "description": "Liste et filtre les pistes indexées de la bibliothèque TagCrate avec leurs IDs numériques stables (1..N).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Recherche libre dans titre, artiste, album ou genre" },
                    "artist": { "type": "string" },
                    "album": { "type": "string" },
                    "genre": { "type": "string" },
                    "year": { "type": "integer" },
                    "min_bpm": { "type": "integer" },
                    "max_bpm": { "type": "integer" },
                    "key": { "type": "string", "description": "Tonalité Camelot (ex. 8A) ou classique (ex. Am)" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 500 },
                    "offset": { "type": "integer", "minimum": 0 }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "get_track_details",
            "description": "Retourne les métadonnées complètes d'une piste par son ID numérique strict ainsi qu'un extrait des paroles si déjà indexées.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "track_id": { "type": "integer", "minimum": 1 }
                },
                "required": ["track_id"],
                "additionalProperties": false
            }
        },
        {
            "name": "list_playlists",
            "description": "Liste toutes les playlists TagCrate existantes avec leur nombre de pistes.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        },
        {
            "name": "get_playlist",
            "description": "Retourne le contenu détaillé d'une playlist par son identifiant.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "playlist_id": { "type": "string" }
                },
                "required": ["playlist_id"],
                "additionalProperties": false
            }
        },
        {
            "name": "create_playlist",
            "description": "Crée une nouvelle playlist TagCrate en référençant strictement des IDs numériques de pistes valides de la bibliothèque.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string" },
                    "description": { "type": "string" },
                    "track_ids": {
                        "type": "array",
                        "items": { "type": "integer", "minimum": 1 }
                    }
                },
                "required": ["name", "track_ids"],
                "additionalProperties": false
            }
        },
        {
            "name": "add_tracks_to_playlist",
            "description": "Ajoute des pistes à une playlist existante exclusivement via leurs IDs numériques stricts.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "playlist_id": { "type": "string" },
                    "track_ids": {
                        "type": "array",
                        "items": { "type": "integer", "minimum": 1 }
                    }
                },
                "required": ["playlist_id", "track_ids"],
                "additionalProperties": false
            }
        },
        {
            "name": "reorder_playlist_tracks",
            "description": "Réordonne les pistes d'une playlist selon une liste ordonnée d'IDs numériques de pistes valides.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "playlist_id": { "type": "string" },
                    "track_ids": {
                        "type": "array",
                        "items": { "type": "integer", "minimum": 1 }
                    }
                },
                "required": ["playlist_id", "track_ids"],
                "additionalProperties": false
            }
        }
    ])
}

fn tool_success(id: Value, structured: Value) -> Response {
    let text = serde_json::to_string_pretty(&structured).unwrap_or_else(|_| structured.to_string());
    jsonrpc_ok(
        id,
        json!({
            "content": [
                {
                    "type": "text",
                    "text": text
                }
            ],
            "structuredContent": structured,
            "isError": false
        }),
    )
}

fn parse_strict_u32_id(val: &Value, field_name: &str) -> Result<u32, String> {
    let raw = val
        .as_u64()
        .ok_or_else(|| format!("Le champ `{field_name}` doit être un entier positif valide."))?;
    if raw == 0 || raw > u64::from(u32::MAX) {
        return Err(format!("ID numérique invalide pour `{field_name}` : {raw}"));
    }
    Ok(raw as u32)
}

fn parse_strict_track_ids(args: &Value) -> Result<Vec<u32>, String> {
    let arr = args
        .get("track_ids")
        .and_then(Value::as_array)
        .ok_or_else(|| "Le champ `track_ids` doit être un tableau d'IDs numériques.".to_string())?;
    let mut ids = Vec::with_capacity(arr.len());
    for item in arr {
        ids.push(parse_strict_u32_id(item, "track_ids")?);
    }
    Ok(ids)
}

fn resolve_tracks_strict(
    core: &McpSharedCore,
    track_ids: &[u32],
) -> Result<Vec<McpIndexedTrack>, String> {
    let snap = core.snapshot.lock().unwrap_or_else(|p| p.into_inner());
    let mut resolved = Vec::with_capacity(track_ids.len());
    for &tid in track_ids {
        let Some(track) = snap.tracks_by_id.get(&tid) else {
            return Err(format!(
                "ID de piste inexistant ou invalide : {tid}. Utilisez list_library_tracks pour obtenir des IDs valides."
            ));
        };
        resolved.push(track.clone());
    }
    Ok(resolved)
}

fn annotate_playlist_with_library_ids(core: &McpSharedCore, playlist: &Playlist) -> Value {
    let snap = core.snapshot.lock().unwrap_or_else(|p| p.into_inner());
    let tracks_json: Vec<Value> = playlist
        .tracks
        .iter()
        .map(|t| {
            let key = normalize_path_key(&t.file_path);
            let track_id = snap.path_to_id.get(&key).copied();
            json!({
                "entryId": t.id,
                "trackId": track_id,
                "artist": t.artist,
                "title": t.title,
                "album": t.album,
                "durationSecs": t.duration_secs,
                "format": t.format,
                "bpm": t.bpm,
                "key": t.initial_key,
            })
        })
        .collect();

    json!({
        "id": playlist.id,
        "name": playlist.name,
        "description": playlist.description,
        "order": playlist.order,
        "trackCount": playlist.tracks.len(),
        "tracks": tracks_json,
    })
}

fn handle_tool_call(core: &McpSharedCore, id: Value, params: &Value) -> Response {
    let Some(tool_name) = params.get("name").and_then(Value::as_str) else {
        return jsonrpc_err(
            StatusCode::OK,
            id,
            -32602,
            "Nom d'outil MCP manquant dans `params.name`.",
        );
    };
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));

    match tool_name {
        "list_library_tracks" => tool_list_library_tracks(core, id, &args),
        "get_track_details" => tool_get_track_details(core, id, &args),
        "list_playlists" => tool_list_playlists(core, id),
        "get_playlist" => tool_get_playlist(core, id, &args),
        "create_playlist" => tool_create_playlist(core, id, &args),
        "add_tracks_to_playlist" => tool_add_tracks_to_playlist(core, id, &args),
        "reorder_playlist_tracks" => tool_reorder_playlist_tracks(core, id, &args),
        unknown => jsonrpc_err(
            StatusCode::OK,
            id,
            -32601,
            format!("Outil MCP inconnu ou non autorisé : {unknown}"),
        ),
    }
}

fn tool_list_library_tracks(core: &McpSharedCore, id: Value, args: &Value) -> Response {
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty());
    let artist = args
        .get("artist")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty());
    let album = args
        .get("album")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty());
    let genre = args
        .get("genre")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty());
    let year = args.get("year").and_then(Value::as_u64).map(|y| y as u32);
    let min_bpm = args
        .get("min_bpm")
        .and_then(Value::as_u64)
        .map(|b| b as u16);
    let max_bpm = args
        .get("max_bpm")
        .and_then(Value::as_u64)
        .map(|b| b as u16);
    let key = args
        .get("key")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty());
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .map(|l| (l as usize).clamp(1, 500))
        .unwrap_or(100);
    let offset = args
        .get("offset")
        .and_then(Value::as_u64)
        .map(|o| o as usize)
        .unwrap_or(0);

    let snap = core.snapshot.lock().unwrap_or_else(|p| p.into_inner());
    let matched: Vec<&McpIndexedTrack> = snap
        .tracks_by_id
        .values()
        .filter(|track| {
            if let Some(ref q) = query {
                let hay = format!(
                    "{} {} {} {} {}",
                    track.artist,
                    track.album_artist,
                    track.title,
                    track.album,
                    track.genre.as_deref().unwrap_or("")
                )
                .to_lowercase();
                if !hay.contains(q) {
                    return false;
                }
            }
            if let Some(ref a) = artist
                && !track.artist.to_lowercase().contains(a)
                && !track.album_artist.to_lowercase().contains(a)
            {
                return false;
            }
            if let Some(ref alb) = album && !track.album.to_lowercase().contains(alb) {
                return false;
            }
            if let Some(ref g) = genre
                && !track
                    .genre
                    .as_deref()
                    .map(|tg| tg.to_lowercase().contains(g))
                    .unwrap_or(false)
            {
                return false;
            }
            if let Some(y) = year && track.year != Some(y) {
                return false;
            }
            if let Some(min) = min_bpm && track.bpm.is_none_or(|b| b < min) {
                return false;
            }
            if let Some(max) = max_bpm && track.bpm.is_none_or(|b| b > max) {
                return false;
            }
            if let Some(ref k) = key
                && !track
                    .key
                    .as_deref()
                    .map(|tk| tk.to_lowercase() == *k)
                    .unwrap_or(false)
            {
                return false;
            }
            true
        })
        .collect();

    let total = matched.len();
    let page: Vec<Value> = matched
        .into_iter()
        .skip(offset)
        .take(limit)
        .map(McpIndexedTrack::to_summary_json)
        .collect();

    tool_success(
        id,
        json!({
            "total": total,
            "offset": offset,
            "limit": limit,
            "tracks": page,
        }),
    )
}

fn tool_get_track_details(core: &McpSharedCore, id: Value, args: &Value) -> Response {
    let Some(raw_id) = args.get("track_id") else {
        return jsonrpc_err(
            StatusCode::OK,
            id,
            -32602,
            "Champ obligatoire `track_id` manquant.",
        );
    };
    let track_id = match parse_strict_u32_id(raw_id, "track_id") {
        Ok(v) => v,
        Err(msg) => return jsonrpc_err(StatusCode::OK, id, -32602, msg),
    };

    let snap = core.snapshot.lock().unwrap_or_else(|p| p.into_inner());
    let Some(track) = snap.tracks_by_id.get(&track_id) else {
        return jsonrpc_err(
            StatusCode::OK,
            id,
            -32602,
            format!("ID de piste inexistant ou invalide : {track_id}"),
        );
    };

    tool_success(id, track.to_detail_json())
}

fn tool_list_playlists(core: &McpSharedCore, id: Value) -> Response {
    let store_path = core.resolve_playlists_path();
    let playlists = match list_playlists_at_path(&store_path) {
        Ok(list) => list,
        Err(err) => return jsonrpc_err(StatusCode::OK, id, -32000, err),
    };
    let items: Vec<Value> = playlists
        .iter()
        .map(|p| {
            json!({
                "id": p.id,
                "name": p.name,
                "description": p.description,
                "order": p.order,
                "trackCount": p.tracks.len(),
            })
        })
        .collect();
    tool_success(id, json!({ "playlists": items }))
}

fn tool_get_playlist(core: &McpSharedCore, id: Value, args: &Value) -> Response {
    let Some(playlist_id) = args
        .get("playlist_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return jsonrpc_err(
            StatusCode::OK,
            id,
            -32602,
            "Champ obligatoire `playlist_id` manquant.",
        );
    };

    let store_path = core.resolve_playlists_path();
    let playlists = match list_playlists_at_path(&store_path) {
        Ok(list) => list,
        Err(err) => return jsonrpc_err(StatusCode::OK, id, -32000, err),
    };
    let Some(found) = playlists.into_iter().find(|p| p.id == playlist_id) else {
        return jsonrpc_err(
            StatusCode::OK,
            id,
            -32602,
            format!("Playlist introuvable : {playlist_id}"),
        );
    };

    tool_success(id, annotate_playlist_with_library_ids(core, &found))
}

fn tool_create_playlist(core: &McpSharedCore, id: Value, args: &Value) -> Response {
    let Some(name) = args
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return jsonrpc_err(
            StatusCode::OK,
            id,
            -32602,
            "Le nom de la playlist (`name`) est obligatoire.",
        );
    };
    let description = args
        .get("description")
        .and_then(Value::as_str)
        .map(str::to_string);
    let track_ids = match parse_strict_track_ids(args) {
        Ok(ids) => ids,
        Err(msg) => return jsonrpc_err(StatusCode::OK, id, -32602, msg),
    };

    // Garde-fou strict : valider TOUS les track_ids AVANT d'écrire quoi que ce soit.
    let resolved_tracks = match resolve_tracks_strict(core, &track_ids) {
        Ok(list) => list,
        Err(msg) => return jsonrpc_err(StatusCode::OK, id, -32602, msg),
    };

    let store_path = core.resolve_playlists_path();
    let created = match create_playlist_at_path(&store_path, name, description) {
        Ok(pl) => pl,
        Err(err) => return jsonrpc_err(StatusCode::OK, id, -32000, err),
    };

    let final_playlist = if resolved_tracks.is_empty() {
        created
    } else {
        let inputs: Vec<PlaylistTrackInput> = resolved_tracks
            .iter()
            .map(McpIndexedTrack::to_playlist_track_input)
            .collect();
        match add_tracks_to_playlist_at_path(&store_path, &created.id, inputs) {
            Ok(updated) => updated,
            Err(err) => return jsonrpc_err(StatusCode::OK, id, -32000, err),
        }
    };

    core.emit_playlists_updated("created", &final_playlist.id);
    tool_success(id, annotate_playlist_with_library_ids(core, &final_playlist))
}

fn tool_add_tracks_to_playlist(core: &McpSharedCore, id: Value, args: &Value) -> Response {
    let Some(playlist_id) = args
        .get("playlist_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return jsonrpc_err(
            StatusCode::OK,
            id,
            -32602,
            "Champ obligatoire `playlist_id` manquant.",
        );
    };
    let track_ids = match parse_strict_track_ids(args) {
        Ok(ids) => ids,
        Err(msg) => return jsonrpc_err(StatusCode::OK, id, -32602, msg),
    };
    let resolved_tracks = match resolve_tracks_strict(core, &track_ids) {
        Ok(list) => list,
        Err(msg) => return jsonrpc_err(StatusCode::OK, id, -32602, msg),
    };

    let store_path = core.resolve_playlists_path();
    let inputs: Vec<PlaylistTrackInput> = resolved_tracks
        .iter()
        .map(McpIndexedTrack::to_playlist_track_input)
        .collect();
    let updated = match add_tracks_to_playlist_at_path(&store_path, playlist_id, inputs) {
        Ok(pl) => pl,
        Err(err) => return jsonrpc_err(StatusCode::OK, id, -32602, err),
    };

    core.emit_playlists_updated("tracks_added", &updated.id);
    tool_success(id, annotate_playlist_with_library_ids(core, &updated))
}

fn tool_reorder_playlist_tracks(core: &McpSharedCore, id: Value, args: &Value) -> Response {
    let Some(playlist_id) = args
        .get("playlist_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return jsonrpc_err(
            StatusCode::OK,
            id,
            -32602,
            "Champ obligatoire `playlist_id` manquant.",
        );
    };
    let track_ids = match parse_strict_track_ids(args) {
        Ok(ids) => ids,
        Err(msg) => return jsonrpc_err(StatusCode::OK, id, -32602, msg),
    };
    let resolved_tracks = match resolve_tracks_strict(core, &track_ids) {
        Ok(list) => list,
        Err(msg) => return jsonrpc_err(StatusCode::OK, id, -32602, msg),
    };

    let store_path = core.resolve_playlists_path();
    let playlists = match list_playlists_at_path(&store_path) {
        Ok(list) => list,
        Err(err) => return jsonrpc_err(StatusCode::OK, id, -32000, err),
    };
    let Some(playlist) = playlists.into_iter().find(|p| p.id == playlist_id) else {
        return jsonrpc_err(
            StatusCode::OK,
            id,
            -32602,
            format!("Playlist introuvable : {playlist_id}"),
        );
    };

    let mut ordered_entry_ids = Vec::with_capacity(resolved_tracks.len());
    for track in &resolved_tracks {
        let target_key = normalize_path_key(&track.file_path);
        let Some(entry) = playlist
            .tracks
            .iter()
            .find(|e| normalize_path_key(&e.file_path) == target_key)
        else {
            return jsonrpc_err(
                StatusCode::OK,
                id,
                -32602,
                format!(
                    "La piste ID {} n'appartient pas à la playlist {}.",
                    track.id, playlist.name
                ),
            );
        };
        ordered_entry_ids.push(entry.id.clone());
    }

    let updated =
        match reorder_playlist_tracks_at_path(&store_path, playlist_id, &ordered_entry_ids) {
            Ok(pl) => pl,
            Err(err) => return jsonrpc_err(StatusCode::OK, id, -32000, err),
        };

    core.emit_playlists_updated("reordered", &updated.id);
    tool_success(id, annotate_playlist_with_library_ids(core, &updated))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{MetadataSource, TrackMetadata, TrackStatus};
    use crate::playlists::PLAYLISTS_FILENAME;

    fn temp_store_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock error")
            .as_nanos();
        std::env::temp_dir().join(format!(
            "tagcrate_mcp_{label}_{}_{nanos}",
            std::process::id()
        ))
    }

    fn make_track(
        path: &str,
        artist: &str,
        title: &str,
        genre: &str,
        bpm: u16,
        key: &str,
        lyrics: Option<&str>,
    ) -> AudioTrackItem {
        AudioTrackItem {
            id: format!("trk_{title}"),
            source_path: path.to_string(),
            file_name: format!("{artist} - {title}.mp3"),
            parent_folder: "Set".to_string(),
            extension: "MP3".to_string(),
            size_bytes: 5_000_000,
            has_protected_keyword: false,
            status: TrackStatus::Completed,
            metadata: Some(TrackMetadata {
                title: title.to_string(),
                artist: artist.to_string(),
                album_artist: artist.to_string(),
                album: "Club Essentials".to_string(),
                track_number: Some(1),
                track_total: Some(8),
                disc_number: Some(1),
                disc_total: Some(1),
                year: Some(2024),
                genre: Some(genre.to_string()),
                artwork_url: None,
                is_compilation: false,
                source: Some(MetadataSource::AppleMusic),
                lyrics: lyrics.map(str::to_string),
                synced_lyrics: None,
                bpm: Some(bpm),
                initial_key: Some(key.to_string()),
            }),
            exported_path: Some(path.to_string()),
            local_artwork_path: None,
            embedded_artwork_path: None,
            review_reason: None,
            candidates: Vec::new(),
            last_query_used: None,
            duration_secs: Some(215),
            bitrate_kbps: Some(320),
            sample_rate_hz: Some(44_100),
            bit_depth: None,
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn e2e_mcp_streamable_http_lifecycle_tools_guardrails_and_shutdown() {
        let dir = temp_store_dir("e2e");
        std::fs::create_dir_all(&dir).unwrap();
        let store_path = dir.join(PLAYLISTS_FILENAME);

        let runtime = McpRuntimeState::new(Some(store_path.clone()));
        let tracks = vec![
            make_track(
                "/tmp/music/Daft Punk - One More Time.mp3",
                "Daft Punk",
                "One More Time",
                "French House",
                123,
                "8A",
                Some("One more time, we're gonna celebrate"),
            ),
            make_track(
                "/tmp/music/Justice - Genesis.mp3",
                "Justice",
                "Genesis",
                "Electro",
                117,
                "5A",
                None,
            ),
            make_track(
                "/tmp/music/Fred again.. - Delilah.mp3",
                "Fred again..",
                "Delilah",
                "House",
                134,
                "9A",
                None,
            ),
        ];
        assert_eq!(runtime.sync_library_snapshot(&tracks), 3);

        // 1. Démarrage réel sur 127.0.0.1:0
        let status = runtime.start_server(Some(0)).await.expect("start mcp");
        assert!(status.active);
        let url = status.url.clone().expect("bound url");
        assert!(url.starts_with("http://127.0.0.1:"));
        assert!(url.ends_with("/mcp"));

        let http = reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("http client");

        // 2. DNS rebinding protection: external Origin rejected with 403
        let bad_origin_resp = http
            .post(&url)
            .header("Origin", "https://evil.example.com")
            .json(&json!({
                "jsonrpc": "2.0",
                "id": 0,
                "method": "initialize",
                "params": {}
            }))
            .send()
            .await
            .expect("bad origin req");
        assert_eq!(bad_origin_resp.status(), reqwest::StatusCode::FORBIDDEN);

        // 3. Handshake initialize (simule Antigravity)
        let init_resp = http
            .post(&url)
            .json(&json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "protocolVersion": "2025-03-26",
                    "clientInfo": { "name": "Antigravity", "version": "1.0.0" }
                }
            }))
            .send()
            .await
            .expect("init req");
        assert_eq!(init_resp.status(), reqwest::StatusCode::OK);
        let session_id = init_resp
            .headers()
            .get(MCP_SESSION_HEADER)
            .expect("Mcp-Session-Id header")
            .to_str()
            .unwrap()
            .to_string();
        let init_body: Value = init_resp.json().await.unwrap();
        assert_eq!(init_body["result"]["serverInfo"]["name"], "TagCrate");

        // Vérifier que Antigravity apparaît bien dans les clients connectés
        let connected = runtime.get_status();
        assert_eq!(connected.clients.len(), 1);
        assert_eq!(connected.clients[0].name, "Antigravity");
        assert_eq!(connected.clients[0].version.as_deref(), Some("1.0.0"));
        assert_eq!(connected.clients[0].session_id, session_id);

        // 4. notifications/initialized + ping
        let notif_resp = http
            .post(&url)
            .header(MCP_SESSION_HEADER, &session_id)
            .json(&json!({
                "jsonrpc": "2.0",
                "method": "notifications/initialized",
                "params": {}
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(notif_resp.status(), reqwest::StatusCode::ACCEPTED);

        let ping_resp: Value = http
            .post(&url)
            .header(MCP_SESSION_HEADER, &session_id)
            .json(&json!({ "jsonrpc": "2.0", "id": 2, "method": "ping" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(ping_resp.get("result").is_some());

        // 5. tools/list : vérifier les 7 outils exacts et zéro outil destructif
        let list_tools: Value = http
            .post(&url)
            .header(MCP_SESSION_HEADER, &session_id)
            .json(&json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/list" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let tool_names: Vec<&str> = list_tools["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            tool_names,
            vec![
                "list_library_tracks",
                "get_track_details",
                "list_playlists",
                "get_playlist",
                "create_playlist",
                "add_tracks_to_playlist",
                "reorder_playlist_tracks",
            ]
        );
        assert!(!tool_names.iter().any(|n| n.contains("delete") || n.contains("remove")));

        // 6. tools/call -> list_library_tracks avec filtre genre + BPM
        let filtered: Value = http
            .post(&url)
            .header(MCP_SESSION_HEADER, &session_id)
            .json(&json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": {
                    "name": "list_library_tracks",
                    "arguments": { "genre": "house", "min_bpm": 120 }
                }
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let matched_tracks = filtered["result"]["structuredContent"]["tracks"]
            .as_array()
            .unwrap();
        assert_eq!(matched_tracks.len(), 2);
        let id_daft = matched_tracks[0]["id"].as_u64().unwrap();
        let id_fred = matched_tracks[1]["id"].as_u64().unwrap();
        assert_eq!(id_daft, 1);
        assert_eq!(id_fred, 3);

        // 7. tools/call -> get_track_details vérifie l'extrait de paroles
        let details: Value = http
            .post(&url)
            .header(MCP_SESSION_HEADER, &session_id)
            .json(&json!({
                "jsonrpc": "2.0",
                "id": 5,
                "method": "tools/call",
                "params": {
                    "name": "get_track_details",
                    "arguments": { "track_id": id_daft }
                }
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(
            details["result"]["structuredContent"]["lyricsExcerpt"],
            "One more time, we're gonna celebrate"
        );

        // 8. tools/call -> create_playlist avec IDs valides -> persistance playlists.json
        let created_pl: Value = http
            .post(&url)
            .header(MCP_SESSION_HEADER, &session_id)
            .json(&json!({
                "jsonrpc": "2.0",
                "id": 6,
                "method": "tools/call",
                "params": {
                    "name": "create_playlist",
                    "arguments": {
                        "name": "Warmup House MCP",
                        "description": "Générée par Antigravity",
                        "track_ids": [id_daft, id_fred]
                    }
                }
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let created_id = created_pl["result"]["structuredContent"]["id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(created_pl["result"]["structuredContent"]["trackCount"], 2);

        // Vérifier persistance réelle sur disque dans playlists.json temporaire
        let persisted = list_playlists_at_path(&store_path).unwrap();
        assert_eq!(persisted.len(), 1);
        assert_eq!(persisted[0].id, created_id);
        assert_eq!(persisted[0].tracks.len(), 2);

        // Reorder via MCP
        let reordered_resp: Value = http
            .post(&url)
            .header(MCP_SESSION_HEADER, &session_id)
            .json(&json!({
                "jsonrpc": "2.0",
                "id": 7,
                "method": "tools/call",
                "params": {
                    "name": "reorder_playlist_tracks",
                    "arguments": {
                        "playlist_id": created_id,
                        "track_ids": [id_fred, id_daft]
                    }
                }
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(
            reordered_resp["result"]["structuredContent"]["tracks"][0]["title"],
            "Delilah"
        );

        // 9. tools/call -> create_playlist avec ID halluciné (999999) -> rejet strict
        let hallucinated: Value = http
            .post(&url)
            .header(MCP_SESSION_HEADER, &session_id)
            .json(&json!({
                "jsonrpc": "2.0",
                "id": 8,
                "method": "tools/call",
                "params": {
                    "name": "create_playlist",
                    "arguments": {
                        "name": "Fake Playlist",
                        "track_ids": [1, 999999]
                    }
                }
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(hallucinated["error"]["code"], -32602);
        assert!(
            hallucinated["error"]["message"]
                .as_str()
                .unwrap()
                .contains("999999")
        );
        // Aucune playlist fantôme créée sur disque
        assert_eq!(list_playlists_at_path(&store_path).unwrap().len(), 1);

        // 10. disconnect_mcp_client -> la session révoquée est rejetée en 401
        let after_disconnect = runtime.disconnect_client(&session_id).unwrap();
        assert!(after_disconnect.clients.is_empty());

        let rejected_resp = http
            .post(&url)
            .header(MCP_SESSION_HEADER, &session_id)
            .json(&json!({ "jsonrpc": "2.0", "id": 9, "method": "tools/list" }))
            .send()
            .await
            .unwrap();
        assert_eq!(rejected_resp.status(), reqwest::StatusCode::UNAUTHORIZED);

        // 11. Arrêt propre du serveur -> socket fermé
        let stopped = runtime.stop_server().await.expect("stop mcp");
        assert!(!stopped.active);
        assert!(stopped.port.is_none());

        let after_stop = http
            .post(&url)
            .json(&json!({ "jsonrpc": "2.0", "id": 10, "method": "ping" }))
            .send()
            .await;
        assert!(after_stop.is_err(), "server socket must be closed after stop");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn generates_distinct_antigravity_and_lmstudio_cursor_mcp_snippets() {
        let antigravity_raw = build_antigravity_config_snippet(47832);
        let antigravity_json: Value =
            serde_json::from_str(&antigravity_raw).expect("valid antigravity json");
        assert_eq!(
            antigravity_json["mcpServers"]["tagcrate"]["serverUrl"],
            "http://127.0.0.1:47832/mcp"
        );
        assert!(antigravity_json["mcpServers"]["tagcrate"].get("url").is_none());

        let standard_raw = build_standard_mcp_config_snippet(47832);
        let standard_json: Value =
            serde_json::from_str(&standard_raw).expect("valid lm studio / cursor json");
        assert_eq!(
            standard_json["mcpServers"]["tagcrate"]["url"],
            "http://127.0.0.1:47832/mcp"
        );
        assert!(
            standard_json["mcpServers"]["tagcrate"]
                .get("serverUrl")
                .is_none()
        );

        let runtime = McpRuntimeState::default();
        let status = runtime.get_status();
        assert!(!status.active);
        assert_eq!(status.config_snippet, antigravity_raw);
        assert_eq!(status.standard_config_snippet, standard_raw);
    }

    #[test]
    fn snapshot_reads_existing_disk_tags_and_filename_before_online_lookup() {
        use lofty::config::WriteOptions;
        use lofty::prelude::*;
        use lofty::tag::{Tag, TagType};

        let dir = std::env::temp_dir().join(format!(
            "tagcrate_mcp_snapshot_tags_{}_{}",
            std::process::id(),
            generate_uuid_v4()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");

        // 1. Fichier MP3 synthétique réel contenant déjà des tags sur disque (avant identification en ligne)
        let mp3_path = dir.join("01 Do What U Want.mp3");
        let mut frame = vec![0u8; 417];
        frame[0] = 0xFF;
        frame[1] = 0xFB;
        frame[2] = 0x90;
        frame[3] = 0x64;
        let mut audio_bytes = Vec::with_capacity(417 * 3);
        for _ in 0..3 {
            audio_bytes.extend_from_slice(&frame);
        }
        std::fs::write(&mp3_path, audio_bytes).expect("write mp3");
        let mut tag = Tag::new(TagType::Id3v2);
        tag.set_title("Do What U Want".to_string());
        tag.set_artist("Lady Gaga".to_string());
        tag.set_album("ARTPOP".to_string());
        tag.set_genre("Pop".to_string());
        tag.insert_text(ItemKey::AlbumArtist, "Lady Gaga".to_string());
        tag.save_to_path(&mp3_path, WriteOptions::default())
            .expect("write tags");

        let runtime = McpRuntimeState::default();
        let synced = runtime.sync_library_snapshot(&[
            AudioTrackItem {
                id: "pending-with-tags".to_string(),
                source_path: mp3_path.to_string_lossy().into_owned(),
                file_name: "01 Do What U Want.mp3".to_string(),
                parent_folder: dir.to_string_lossy().into_owned(),
                extension: "MP3".to_string(),
                size_bytes: 1251,
                has_protected_keyword: false,
                status: crate::models::TrackStatus::Pending,
                metadata: None,
                exported_path: None,
                local_artwork_path: None,
                embedded_artwork_path: None,
                review_reason: None,
                candidates: Vec::new(),
                last_query_used: None,
                duration_secs: Some(227),
                bitrate_kbps: Some(128),
                sample_rate_hz: Some(44100),
                bit_depth: None,
            },
            AudioTrackItem {
                id: "pending-filename-only".to_string(),
                source_path: "/tmp/nonexistent/Daft Punk - One More Time.mp3".to_string(),
                file_name: "Daft Punk - One More Time.mp3".to_string(),
                parent_folder: "Downloads".to_string(),
                extension: "MP3".to_string(),
                size_bytes: 4_000_000,
                has_protected_keyword: false,
                status: crate::models::TrackStatus::Pending,
                metadata: None,
                exported_path: None,
                local_artwork_path: None,
                embedded_artwork_path: None,
                review_reason: None,
                candidates: Vec::new(),
                last_query_used: None,
                duration_secs: Some(320),
                bitrate_kbps: Some(320),
                sample_rate_hz: Some(44100),
                bit_depth: None,
            },
        ]);
        assert_eq!(synced, 2);

        let tracks = runtime.snapshot_tracks();
        assert_eq!(tracks[0].artist, "Lady Gaga");
        assert_eq!(tracks[0].title, "Do What U Want");
        assert_eq!(tracks[0].album, "ARTPOP");
        assert_eq!(tracks[0].genre.as_deref(), Some("Pop"));

        assert_eq!(tracks[1].artist, "Daft Punk");
        assert_eq!(tracks[1].title, "One More Time");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
