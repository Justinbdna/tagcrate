//! Client API publique Deezer (sans clé API).
//!
//! Utilise `https://api.deezer.com/search` pour la recherche de pistes et
//! `/album/{id}` pour enrichir l'année de sortie, le genre et `album_artist`.

use std::collections::HashMap;
use std::future::Future;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use reqwest::Client;
use serde::Deserialize;
use tokio::sync::Mutex;

use crate::identification::merge::resolve_ios_safe_album_artist;
use crate::identification::normalizer::{NormalizedQuery, clean_genre, to_nfc};
use crate::models::{AlbumTracklistResult, MetadataSource, ReleaseType, TrackCandidate};
use crate::tagger::rules::{
    RawMetadataInput, album_release_score_adjustment, extract_primary_artist,
    is_compilation_artist_value, normalize_album_name, normalize_for_match,
    normalize_track_metadata,
};

const DEEZER_SEARCH_URL: &str = "https://api.deezer.com/search";
const DEEZER_TRACK_URL: &str = "https://api.deezer.com/track";
const DEEZER_ALBUM_URL: &str = "https://api.deezer.com/album";
const DEEZER_TIMEOUT_SECS: u64 = 12;
const DEEZER_MIN_GAP_MS: u64 = 350;
const MAX_DEEZER_CANDIDATES: usize = 8;
/// Plafond strict d'enrichissement `/track/{id}` + `/album/{id}` par recherche (top 3 max).
pub const MAX_ENRICHED_CANDIDATES: usize = 3;
const DEEZER_ALBUM_CACHE_MAX_ENTRIES: usize = 512;
const DEEZER_TRACK_CACHE_MAX_ENTRIES: usize = 1024;

#[derive(Debug, Deserialize)]
struct DeezerSearchResponse {
    #[serde(default)]
    data: Vec<DeezerTrack>,
}

#[derive(Debug, Deserialize)]
struct DeezerTrack {
    id: Option<u64>,
    title: Option<String>,
    duration: Option<u64>,
    bpm: Option<f32>,
    track_position: Option<u32>,
    disk_number: Option<u32>,
    artist: Option<DeezerArtist>,
    album: Option<DeezerAlbum>,
}

#[derive(Debug, Deserialize, Clone)]
pub struct DeezerTrackDetail {
    pub id: Option<u64>,
    pub title: Option<String>,
    pub duration: Option<u64>,
    pub bpm: Option<f32>,
    pub track_position: Option<u32>,
    pub disk_number: Option<u32>,
    pub release_date: Option<String>,
    pub artist: Option<DeezerArtist>,
    pub album: Option<DeezerAlbum>,
}

#[derive(Debug, Deserialize, Clone)]
pub struct DeezerArtist {
    pub name: Option<String>,
}

#[derive(Debug, Deserialize, Clone)]
pub struct DeezerAlbum {
    pub id: Option<u64>,
    pub title: Option<String>,
    pub cover_xl: Option<String>,
    pub cover_big: Option<String>,
    pub release_date: Option<String>,
    pub record_type: Option<String>,
    pub artist: Option<DeezerArtist>,
}

#[derive(Debug, Deserialize, Clone)]
pub struct DeezerAlbumDetail {
    pub release_date: Option<String>,
    pub nb_tracks: Option<u32>,
    pub record_type: Option<String>,
    pub cover_xl: Option<String>,
    pub cover_big: Option<String>,
    pub artist: Option<DeezerArtist>,
    pub genres: Option<DeezerGenresEnvelope>,
}

#[derive(Debug, Deserialize, Clone)]
pub struct DeezerGenresEnvelope {
    #[serde(default)]
    pub data: Vec<DeezerGenre>,
}

#[derive(Debug, Deserialize, Clone)]
pub struct DeezerGenre {
    pub name: Option<String>,
}

/// Entrée parsée depuis `/search` Deezer conservant `track_id` et `album_id` pour l'enrichissement `/track/{id}` + `/album/{id}`.
#[derive(Debug, Clone)]
pub struct DeezerSearchItem {
    pub track_id: Option<u64>,
    pub album_id: Option<u64>,
    pub candidate: TrackCandidate,
}

fn http_client() -> Result<&'static Client, String> {
    static CLIENT: OnceLock<Result<Client, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            Client::builder()
                .user_agent(concat!("TagCrate/", env!("CARGO_PKG_VERSION"), " (Open Source Local Music Tagger)"))
                .timeout(Duration::from_secs(DEEZER_TIMEOUT_SECS))
                .build()
                .map_err(|err| format!("Impossible d'initialiser le client HTTP Deezer : {err}"))
        })
        .as_ref()
        .map_err(|e| e.clone())
}

fn rate_limiter() -> &'static Mutex<Option<Instant>> {
    static LIMITER: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
    LIMITER.get_or_init(|| Mutex::new(None))
}

async fn enforce_rate_limit() {
    let mut last = rate_limiter().lock().await;
    if let Some(prev) = *last {
        let min_gap = Duration::from_millis(DEEZER_MIN_GAP_MS);
        let elapsed = prev.elapsed();
        if elapsed < min_gap {
            tokio::time::sleep(min_gap - elapsed).await;
        }
    }
    *last = Some(Instant::now());
}

fn extract_year(date: Option<&str>) -> Option<u32> {
    date?
        .get(0..4)?
        .parse::<u32>()
        .ok()
        .filter(|y| (1900..=2100).contains(y))
}

/// Convertit un champ BPM Deezer (ex. `116.0` ou `0.0`) en entier valide `u16` (20..=300).
pub fn parse_valid_bpm(raw: Option<f32>) -> Option<u16> {
    let val = raw?;
    if !val.is_finite() || val <= 0.0 {
        return None;
    }
    let rounded = val.round() as i32;
    if (20..=300).contains(&rounded) {
        Some(rounded as u16)
    } else {
        None
    }
}

fn score_candidate(
    query: &str,
    artist: &str,
    title: &str,
    album: Option<&str>,
    collection_artist: Option<&str>,
    is_compilation: bool,
) -> f32 {
    let norm_query = normalize_for_match(query);
    let norm_cand = normalize_for_match(&format!("{artist} {title}"));
    let base = if norm_query.is_empty() || norm_cand.is_empty() {
        0.5
    } else {
        let q_tokens: Vec<&str> = norm_query.split_whitespace().collect();
        let c_tokens: Vec<&str> = norm_cand.split_whitespace().collect();
        let matched = q_tokens
            .iter()
            .filter(|tok| c_tokens.contains(tok))
            .count();

        if matched == 0 {
            0.35
        } else {
            let recall = matched as f32 / q_tokens.len().max(1) as f32;
            let dice = (2.0 * matched as f32) / (q_tokens.len() + c_tokens.len()).max(1) as f32;
            (recall * 0.7 + dice * 0.3).clamp(0.4, 0.96)
        }
    };

    let primary = extract_primary_artist(artist);
    let adj = album_release_score_adjustment(collection_artist, album, &primary, is_compilation);
    (base + adj).clamp(0.15, 0.96)
}

fn map_deezer_record_type(record_type: Option<&str>, is_compilation: bool) -> Option<ReleaseType> {
    if is_compilation {
        return Some(ReleaseType::Compilation);
    }
    let rec = record_type?.trim().to_ascii_lowercase();
    match rec.as_str() {
        "album" => Some(ReleaseType::Album),
        "single" => Some(ReleaseType::Single),
        "ep" => Some(ReleaseType::Ep),
        "compile" | "compilation" => Some(ReleaseType::Compilation),
        _ => None,
    }
}

/// Parse la réponse JSON de l'endpoint détail Deezer `GET /track/{id}`.
pub fn parse_deezer_track_detail_json(json: &str) -> Result<DeezerTrackDetail, String> {
    serde_json::from_str(json)
        .map_err(|err| format!("Réponse JSON détail piste Deezer invalide : {err}"))
}

/// Enrichit un candidat Deezer avec la réponse détaillée `/track/{id}` :
/// `track_number`, `disc_number`, `album_artist`, pochette HD (`cover_xl`), année, durée et BPM.
pub fn apply_track_detail(cand: &mut TrackCandidate, detail: DeezerTrackDetail) {
    if let Some(pos) = detail.track_position.filter(|&n| n > 0) {
        cand.track_number = Some(pos);
    }
    if let Some(disk) = detail.disk_number.filter(|&n| n > 0) {
        cand.disc_number = Some(disk);
    }
    if let Some(dur) = detail.duration.filter(|&d| d > 0) {
        cand.duration_secs = Some(dur);
    }
    if let Some(bpm) = parse_valid_bpm(detail.bpm) {
        cand.bpm = Some(bpm);
    }
    if cand.year.is_none() {
        cand.year = extract_year(detail.release_date.as_deref())
            .or_else(|| detail.album.as_ref().and_then(|a| extract_year(a.release_date.as_deref())));
    }

    if let Some(album) = detail.album {
        if let Some(hd_cover) = album
            .cover_xl
            .as_deref()
            .or(album.cover_big.as_deref())
            .map(str::trim)
            .filter(|u| u.starts_with("http"))
        {
            // Préférer cover_xl (1000x1000) si absent ou si la pochette actuelle est moins HD
            let current_is_xl = cand
                .artwork_url
                .as_deref()
                .is_some_and(|u| u.contains("1000x1000"));
            if !current_is_xl || hd_cover.contains("1000x1000") {
                cand.artwork_url = Some(hd_cover.to_string());
            }
        }
        if let Some(alb_artist) = album
            .artist
            .and_then(|a| a.name)
            .map(|s| to_nfc(s.trim()))
            .filter(|s| !s.is_empty())
        {
            if is_compilation_artist_value(&alb_artist) {
                cand.is_compilation = true;
                cand.album_artist = "Various Artists".to_string();
            } else {
                cand.is_compilation = false;
                cand.album_artist =
                    resolve_ios_safe_album_artist(Some(&alb_artist), &cand.artist, false);
            }
        }
        if let Some(rt) = map_deezer_record_type(album.record_type.as_deref(), cand.is_compilation)
        {
            cand.release_type = Some(rt);
        }
    }

    cand.title = to_nfc(&cand.title);
    cand.artist = to_nfc(&cand.artist);
    cand.album = to_nfc(&cand.album);
    cand.album_artist = resolve_ios_safe_album_artist(
        Some(&cand.album_artist),
        &cand.artist,
        cand.is_compilation,
    );
}

pub fn apply_album_detail(cand: &mut TrackCandidate, detail: DeezerAlbumDetail, query: &str) {
    if cand.year.is_none() {
        cand.year = extract_year(detail.release_date.as_deref());
    }
    if cand.track_total.is_none() {
        cand.track_total = detail.nb_tracks.filter(|&n| n > 0);
    }
    if let Some(hd_cover) = detail
        .cover_xl
        .as_deref()
        .or(detail.cover_big.as_deref())
        .map(str::trim)
        .filter(|u| u.starts_with("http"))
    {
        let current_is_xl = cand
            .artwork_url
            .as_deref()
            .is_some_and(|u| u.contains("1000x1000"));
        if !current_is_xl || hd_cover.contains("1000x1000") {
            cand.artwork_url = Some(hd_cover.to_string());
        }
    }

    let mut col_artist_for_score: Option<String> = None;
    let mut is_single_artist_compile = false;

    if let Some(alb_artist) = detail
        .artist
        .and_then(|a| a.name)
        .map(|s| to_nfc(s.trim()))
        .filter(|s| !s.is_empty())
    {
        if is_compilation_artist_value(&alb_artist) {
            cand.is_compilation = true;
            cand.album_artist = "Various Artists".to_string();
            col_artist_for_score = Some("Various Artists".to_string());
        } else {
            let primary = resolve_ios_safe_album_artist(Some(&alb_artist), &cand.artist, false);
            if !primary.is_empty() {
                cand.is_compilation = false;
                cand.album_artist = primary.clone();
                col_artist_for_score = Some(primary);
            }
        }
    }

    if let Some(rec_type) = detail.record_type.as_deref().map(str::trim) {
        if rec_type.eq_ignore_ascii_case("ep") {
            let suffixed = format!("{} - EP", cand.album);
            cand.album = to_nfc(&normalize_album_name(
                Some(&suffixed),
                &cand.title,
                cand.track_total,
            ));
            cand.release_type = Some(ReleaseType::Ep);
        } else if rec_type.eq_ignore_ascii_case("single") {
            let suffixed = format!("{} - Single", cand.album);
            cand.album = to_nfc(&normalize_album_name(
                Some(&suffixed),
                &cand.title,
                cand.track_total,
            ));
            cand.release_type = Some(ReleaseType::Single);
        } else if rec_type.eq_ignore_ascii_case("album") && !cand.is_compilation {
            cand.release_type = Some(ReleaseType::Album);
        } else if rec_type.eq_ignore_ascii_case("compile") {
            if cand.is_compilation {
                cand.release_type = Some(ReleaseType::Compilation);
            } else {
                // Compilation rétrospective d'un seul artiste (ex. "Best of Lady Gaga") :
                // conserve l'artiste principal (jamais Various Artists), mais légère pénalité face à un album studio.
                is_single_artist_compile = true;
                cand.release_type = Some(ReleaseType::Album);
            }
        }
    }

    if cand.genre.is_none() {
        cand.genre = detail
            .genres
            .and_then(|g| g.data.into_iter().next())
            .and_then(|g| g.name)
            .and_then(|raw| clean_genre(Some(&raw)));
    }

    let mut updated_score = score_candidate(
        query,
        &cand.artist,
        &cand.title,
        Some(&cand.album),
        col_artist_for_score.as_deref(),
        cand.is_compilation,
    );
    if is_single_artist_compile {
        updated_score = (updated_score - 0.06).max(0.15);
    }
    cand.confidence_score = updated_score;
}

fn sort_deezer_items(parsed: &mut [DeezerSearchItem]) {
    parsed.sort_by(|a, b| {
        b.candidate
            .confidence_score
            .total_cmp(&a.candidate.confidence_score)
            .then_with(|| a.candidate.is_compilation.cmp(&b.candidate.is_compilation))
    });
}

/// Parse la réponse JSON de `/search` Deezer en `DeezerSearchItem` avec `track_id` et `album_id`.
pub fn parse_deezer_search_items(json: &str, query: &str) -> Result<Vec<DeezerSearchItem>, String> {
    let envelope: DeezerSearchResponse =
        serde_json::from_str(json).map_err(|err| format!("Réponse JSON Deezer invalide : {err}"))?;

    let mut parsed = Vec::new();
    for track in envelope.data {
        let Some(raw_title) = track
            .title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let Some(raw_artist) = track
            .artist
            .as_ref()
            .and_then(|a| a.name.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };

        let album_id = track.album.as_ref().and_then(|a| a.id);
        let raw_album = track
            .album
            .as_ref()
            .and_then(|a| a.title.as_deref())
            .map(|s| to_nfc(s.trim()))
            .filter(|s| !s.is_empty());
        let album_artist_hint = track
            .album
            .as_ref()
            .and_then(|a| a.artist.as_ref())
            .and_then(|a| a.name.as_deref())
            .map(|s| to_nfc(s.trim()))
            .filter(|s| !s.is_empty());
        let artwork_url = track.album.as_ref().and_then(|a| {
            a.cover_xl
                .as_deref()
                .or(a.cover_big.as_deref())
                .map(str::trim)
                .filter(|u| u.starts_with("http"))
                .map(str::to_string)
        });
        let year = track
            .album
            .as_ref()
            .and_then(|a| extract_year(a.release_date.as_deref()));

        let normalized = normalize_track_metadata(RawMetadataInput {
            title: to_nfc(raw_title),
            artist: to_nfc(raw_artist),
            collection_artist: album_artist_hint,
            album: raw_album,
            track_number: track.track_position.filter(|&n| n > 0),
            track_total: None,
            disc_number: track.disk_number.filter(|&n| n > 0),
            disc_total: None,
            year,
            genre: None,
            artwork_url,
            is_compilation: false,
            source: MetadataSource::Deezer,
        });

        let initial_release_type = map_deezer_record_type(
            track
                .album
                .as_ref()
                .and_then(|a| a.record_type.as_deref()),
            normalized.is_compilation,
        );

        let score = score_candidate(
            query,
            &normalized.artist,
            &normalized.title,
            Some(&normalized.album),
            None,
            normalized.is_compilation,
        );
        parsed.push(DeezerSearchItem {
            track_id: track.id,
            album_id,
            candidate: TrackCandidate {
                title: to_nfc(&normalized.title),
                artist: to_nfc(&normalized.artist),
                album_artist: resolve_ios_safe_album_artist(
                    Some(&normalized.album_artist),
                    &normalized.artist,
                    normalized.is_compilation,
                ),
                album: to_nfc(&normalized.album),
                track_number: normalized.track_number,
                track_total: normalized.track_total,
                disc_number: normalized.disc_number,
                disc_total: normalized.disc_total,
                year: normalized.year,
                genre: clean_genre(normalized.genre.as_deref()),
                artwork_url: normalized.artwork_url,
                is_compilation: normalized.is_compilation,
                storefront: "Deezer".to_string(),
                confidence_score: score,
                source: Some(MetadataSource::Deezer),
                platform: Some("Deezer".to_string()),
                duration_secs: track.duration.filter(|&d| d > 0),
                bpm: parse_valid_bpm(track.bpm),
                release_type: initial_release_type,
                album_id: album_id.map(|id| id.to_string()),
            },
        });
    }

    sort_deezer_items(&mut parsed);
    parsed.truncate(MAX_DEEZER_CANDIDATES);
    Ok(parsed)
}

/// Parse la réponse JSON de `/search` Deezer et retourne `(album_id, TrackCandidate)` triés par pertinence.
pub fn parse_deezer_search_json(
    json: &str,
    query: &str,
) -> Result<Vec<(Option<u64>, TrackCandidate)>, String> {
    let items = parse_deezer_search_items(json, query)?;
    Ok(items
        .into_iter()
        .map(|item| (item.album_id, item.candidate))
        .collect())
}

type TrackDetailCache = std::sync::Mutex<HashMap<u64, DeezerTrackDetail>>;
type AlbumDetailCache = std::sync::Mutex<HashMap<u64, DeezerAlbumDetail>>;

fn track_detail_cache() -> &'static TrackDetailCache {
    static CACHE: OnceLock<TrackDetailCache> = OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

fn album_detail_cache() -> &'static AlbumDetailCache {
    static CACHE: OnceLock<AlbumDetailCache> = OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

async fn resolve_cached_detail<T, F, Fut>(
    cache: &std::sync::Mutex<HashMap<u64, T>>,
    max_entries: usize,
    id: u64,
    fetch: F,
) -> Option<T>
where
    T: Clone,
    F: FnOnce(u64) -> Fut,
    Fut: Future<Output = Option<T>>,
{
    if let Ok(guard) = cache.lock()
        && let Some(hit) = guard.get(&id)
    {
        return Some(hit.clone());
    }

    let fetched = fetch(id).await?;

    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= max_entries && !guard.contains_key(&id) {
            guard.clear();
        }
        guard.insert(id, fetched.clone());
    }

    Some(fetched)
}

async fn fetch_track_detail(track_id: u64) -> Option<DeezerTrackDetail> {
    let client = http_client().ok()?;
    enforce_rate_limit().await;
    let url = format!("{DEEZER_TRACK_URL}/{track_id}");
    let resp = client.get(url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.json::<DeezerTrackDetail>().await.ok()
}

async fn fetch_album_detail(album_id: u64) -> Option<DeezerAlbumDetail> {
    let client = http_client().ok()?;
    enforce_rate_limit().await;
    let url = format!("{DEEZER_ALBUM_URL}/{album_id}");
    let resp = client.get(url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.json::<DeezerAlbumDetail>().await.ok()
}

async fn enrich_parsed_items_with_caches<FT, FutT, FA, FutA>(
    parsed: &mut [DeezerSearchItem],
    cleaned_query: &str,
    track_cache: &TrackDetailCache,
    album_cache: &AlbumDetailCache,
    mut fetch_track: FT,
    mut fetch_album: FA,
) where
    FT: FnMut(u64) -> FutT,
    FutT: Future<Output = Option<DeezerTrackDetail>>,
    FA: FnMut(u64) -> FutA,
    FutA: Future<Output = Option<DeezerAlbumDetail>>,
{
    let mut enriched_count = 0usize;

    for item in parsed.iter_mut() {
        if enriched_count >= MAX_ENRICHED_CANDIDATES {
            break;
        }

        let mut enriched_this = false;

        // 1. Appel obligatoire `/track/{id}` (avec cache mémoire cross-requêtes par `track_id`)
        if let Some(track_id) = item.track_id
            && let Some(track_detail) = resolve_cached_detail(
                track_cache,
                DEEZER_TRACK_CACHE_MAX_ENTRIES,
                track_id,
                &mut fetch_track,
            )
            .await
        {
            if item.album_id.is_none() {
                item.album_id = track_detail.album.as_ref().and_then(|a| a.id);
            }
            if item.candidate.album_id.is_none() {
                item.candidate.album_id = item.album_id.map(|id| id.to_string());
            }
            apply_track_detail(&mut item.candidate, track_detail);
            enriched_this = true;
        }

        // 2. Appel `/album/{id}` (avec cache mémoire cross-requêtes par `album_id`)
        if let Some(album_id) = item.album_id
            && let Some(detail) = resolve_cached_detail(
                album_cache,
                DEEZER_ALBUM_CACHE_MAX_ENTRIES,
                album_id,
                &mut fetch_album,
            )
            .await
        {
            apply_album_detail(&mut item.candidate, detail, cleaned_query);
            enriched_this = true;
        }

        if enriched_this {
            enriched_count += 1;
        }
    }

    sort_deezer_items(parsed);
}

/// Recherche publique Deezer (`https://api.deezer.com/search`) avec enrichissement plafonné au
/// top 3 (`/track/{id}` + `/album/{id}`) et cache mémoire persistant par `track_id` et `album_id`.
pub async fn search_candidates(raw_query: &str) -> Result<Vec<TrackCandidate>, String> {
    let cleaned = to_nfc(raw_query)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if cleaned.is_empty() {
        return Ok(Vec::new());
    }

    let client = http_client()?;
    enforce_rate_limit().await;

    let response = client
        .get(DEEZER_SEARCH_URL)
        .query(&[("q", cleaned.as_str()), ("limit", "12")])
        .send()
        .await
        .map_err(|err| format!("Erreur réseau Deezer : {err}"))?;

    if !response.status().is_success() {
        return Err(format!(
            "API Deezer a répondu avec le statut HTTP {}",
            response.status()
        ));
    }

    let body = response
        .text()
        .await
        .map_err(|err| format!("Impossible de lire la réponse Deezer : {err}"))?;

    let mut parsed = parse_deezer_search_items(&body, &cleaned)?;

    enrich_parsed_items_with_caches(
        &mut parsed,
        &cleaned,
        track_detail_cache(),
        album_detail_cache(),
        fetch_track_detail,
        fetch_album_detail,
    )
    .await;

    Ok(parsed.into_iter().map(|item| item.candidate).collect())
}

/// Point d'entrée structuré pour le moteur d'identification (`DeezerProvider`).
pub async fn search_candidates_for_query(
    query: &NormalizedQuery,
) -> Result<Vec<TrackCandidate>, String> {
    search_candidates(&query.api_query).await
}

#[derive(Debug, Deserialize)]
struct DeezerAlbumFullResponse {
    id: Option<u64>,
    title: Option<String>,
    cover_xl: Option<String>,
    cover_big: Option<String>,
    release_date: Option<String>,
    nb_tracks: Option<u32>,
    record_type: Option<String>,
    artist: Option<DeezerArtist>,
    genres: Option<DeezerGenresEnvelope>,
    tracks: Option<DeezerAlbumTracksEnvelope>,
}

#[derive(Debug, Deserialize)]
struct DeezerAlbumTracksEnvelope {
    #[serde(default)]
    data: Vec<DeezerAlbumTrackItem>,
}

#[derive(Debug, Deserialize)]
struct DeezerAlbumTrackItem {
    title: Option<String>,
    duration: Option<u64>,
    track_position: Option<u32>,
    disk_number: Option<u32>,
    artist: Option<DeezerArtist>,
}

#[derive(Debug, Deserialize)]
struct DeezerAlbumSearchResponse {
    #[serde(default)]
    data: Vec<DeezerAlbum>,
}

pub fn parse_deezer_album_tracklist_json(json: &str) -> Result<AlbumTracklistResult, String> {
    let payload: DeezerAlbumFullResponse = serde_json::from_str(json)
        .map_err(|err| format!("Réponse JSON album Deezer invalide : {err}"))?;

    let album_title = payload
        .title
        .as_deref()
        .map(|s| to_nfc(s.trim()))
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Album Deezer sans titre.".to_string())?;

    let raw_album_artist = payload
        .artist
        .as_ref()
        .and_then(|a| a.name.as_deref())
        .map(|s| to_nfc(s.trim()))
        .filter(|s| !s.is_empty())
        .unwrap_or_default();

    let is_comp = is_compilation_artist_value(&raw_album_artist);
    let album_artist = if is_comp {
        "Various Artists".to_string()
    } else {
        raw_album_artist.clone()
    };

    let artwork_url = payload
        .cover_xl
        .as_deref()
        .or(payload.cover_big.as_deref())
        .map(str::trim)
        .filter(|u| u.starts_with("http"))
        .map(str::to_string);
    let year = extract_year(payload.release_date.as_deref());
    let genre = payload
        .genres
        .and_then(|g| g.data.into_iter().next())
        .and_then(|g| g.name)
        .and_then(|raw| clean_genre(Some(&raw)));
    let release_type = map_deezer_record_type(payload.record_type.as_deref(), is_comp);
    let album_id_str = payload.id.map(|id| id.to_string());

    let raw_tracks = payload.tracks.map(|t| t.data).unwrap_or_default();
    let track_total = payload
        .nb_tracks
        .filter(|&n| n > 0)
        .or_else(|| (!raw_tracks.is_empty()).then_some(raw_tracks.len() as u32));
    let max_disc = raw_tracks
        .iter()
        .filter_map(|t| t.disk_number)
        .max()
        .filter(|&d| d > 1);

    let mut tracks = Vec::with_capacity(raw_tracks.len());
    for (idx, item) in raw_tracks.into_iter().enumerate() {
        let Some(raw_title) = item
            .title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let raw_artist = item
            .artist
            .as_ref()
            .and_then(|a| a.name.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(album_artist.as_str());

        let track_number = item.track_position.filter(|&n| n > 0).or(Some((idx + 1) as u32));
        let disc_number = item.disk_number.filter(|&n| n > 0).or(Some(1));

        let normalized = normalize_track_metadata(RawMetadataInput {
            title: to_nfc(raw_title),
            artist: to_nfc(raw_artist),
            collection_artist: (!album_artist.is_empty()).then(|| album_artist.clone()),
            album: Some(album_title.clone()),
            track_number,
            track_total,
            disc_number,
            disc_total: max_disc,
            year,
            genre: genre.clone(),
            artwork_url: artwork_url.clone(),
            is_compilation: is_comp,
            source: MetadataSource::Deezer,
        });

        tracks.push(TrackCandidate {
            title: to_nfc(&normalized.title),
            artist: to_nfc(&normalized.artist),
            album_artist: resolve_ios_safe_album_artist(
                Some(&normalized.album_artist),
                &normalized.artist,
                normalized.is_compilation,
            ),
            album: to_nfc(&normalized.album),
            track_number: normalized.track_number,
            track_total: normalized.track_total,
            disc_number: normalized.disc_number,
            disc_total: normalized.disc_total,
            year: normalized.year,
            genre: clean_genre(normalized.genre.as_deref()),
            artwork_url: normalized.artwork_url,
            is_compilation: normalized.is_compilation,
            storefront: "Deezer".to_string(),
            confidence_score: 0.95,
            source: Some(MetadataSource::Deezer),
            platform: Some("Deezer".to_string()),
            duration_secs: item.duration.filter(|&d| d > 0),
            bpm: None,
            release_type,
            album_id: album_id_str.clone(),
        });
    }

    tracks.sort_by_key(|t| (t.disc_number.unwrap_or(1), t.track_number.unwrap_or(u32::MAX)));

    Ok(AlbumTracklistResult {
        album: album_title,
        album_artist: if album_artist.is_empty() {
            tracks
                .first()
                .map(|t| t.album_artist.clone())
                .unwrap_or_default()
        } else {
            album_artist
        },
        year,
        genre,
        artwork_url,
        source: MetadataSource::Deezer,
        tracks,
    })
}

/// Récupère la tracklist complète d'un album Deezer via `/album/{id}` (ou recherche album fallback).
pub async fn fetch_album_tracklist(
    album_id: Option<&str>,
    album: &str,
    artist: &str,
) -> Result<AlbumTracklistResult, String> {
    let client = http_client()?;
    let resolved_id: u64 = if let Some(id) = album_id.and_then(|s| s.trim().parse::<u64>().ok()) {
        id
    } else {
        let query = format!("{artist} {album}").trim().to_string();
        if query.is_empty() {
            return Err("Aucun identifiant ou nom d'album Deezer fourni.".to_string());
        }
        enforce_rate_limit().await;
        let search_resp = client
            .get("https://api.deezer.com/search/album")
            .query(&[("q", query.as_str()), ("limit", "5")])
            .send()
            .await
            .map_err(|err| format!("Erreur réseau recherche album Deezer : {err}"))?;
        if !search_resp.status().is_success() {
            return Err(format!(
                "API Deezer album a répondu avec le statut HTTP {}",
                search_resp.status()
            ));
        }
        let search_payload: DeezerAlbumSearchResponse = search_resp
            .json()
            .await
            .map_err(|err| format!("Réponse recherche album Deezer invalide : {err}"))?;
        let norm_album = normalize_for_match(album);
        search_payload
            .data
            .iter()
            .find(|a| {
                a.title
                    .as_deref()
                    .is_some_and(|t| normalize_for_match(t) == norm_album)
            })
            .or_else(|| search_payload.data.first())
            .and_then(|a| a.id)
            .ok_or_else(|| format!("Album introuvable sur Deezer : {album}"))?
    };

    enforce_rate_limit().await;
    let url = format!("{DEEZER_ALBUM_URL}/{resolved_id}");
    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|err| format!("Erreur réseau détail album Deezer : {err}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "API Deezer détail album a répondu avec le statut HTTP {}",
            resp.status()
        ));
    }
    let body = resp
        .text()
        .await
        .map_err(|err| format!("Impossible de lire la réponse album Deezer : {err}"))?;
    parse_deezer_album_tracklist_json(&body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_deezer_search_json_with_cover_xl_and_duration() {
        let sample = r#"{
            "data": [
                {
                    "title": "Get Lucky (feat. Pharrell Williams)",
                    "duration": 248,
                    "bpm": 116.2,
                    "track_position": 8,
                    "disk_number": 1,
                    "artist": { "name": "Daft Punk" },
                    "album": {
                        "id": 6575789,
                        "title": "Random Access Memories",
                        "cover_xl": "https://e-cdns-images.dzcdn.net/images/cover/abc/1000x1000-000000-80-0-0.jpg",
                        "release_date": "2013-05-17"
                    }
                }
            ]
        }"#;

        let results =
            parse_deezer_search_json(sample, "Daft Punk Get Lucky").expect("valid deezer json");
        assert_eq!(results.len(), 1);
        let (album_id, cand) = &results[0];
        assert_eq!(*album_id, Some(6575789));
        assert_eq!(cand.artist, "Daft Punk");
        assert_eq!(cand.title, "Get Lucky (feat. Pharrell Williams)");
        assert_eq!(cand.album, "Random Access Memories");
        assert_eq!(cand.year, Some(2013));
        assert_eq!(cand.duration_secs, Some(248));
        assert_eq!(cand.bpm, Some(116));
        assert_eq!(parse_valid_bpm(Some(0.0)), None);
        assert_eq!(parse_valid_bpm(Some(999.0)), None);
        assert_eq!(cand.source, Some(MetadataSource::Deezer));
        assert_eq!(cand.platform.as_deref(), Some("Deezer"));
        assert!(cand.artwork_url.as_deref().unwrap().contains("1000x1000"));
    }

    #[test]
    fn reranks_studio_album_above_various_artists_compilation_after_album_detail() {
        let sample = r#"{
            "data": [
                {
                    "title": "Do What U Want",
                    "duration": 227,
                    "track_position": 4,
                    "disk_number": 1,
                    "artist": { "name": "Lady Gaga" },
                    "album": {
                        "id": 1001,
                        "title": "Pop Hits Collection",
                        "release_date": "2014-01-01"
                    }
                },
                {
                    "title": "Do What U Want",
                    "duration": 227,
                    "track_position": 7,
                    "disk_number": 1,
                    "artist": { "name": "Lady Gaga" },
                    "album": {
                        "id": 2002,
                        "title": "ARTPOP",
                        "release_date": "2013-11-06"
                    }
                }
            ]
        }"#;

        let mut parsed =
            parse_deezer_search_json(sample, "Lady Gaga Do What U Want").expect("valid json");
        assert_eq!(parsed.len(), 2);

        // Simule l'enrichissement /album/{id} : #1001 est Various Artists, #2002 est Lady Gaga studio
        for (album_id, cand) in &mut parsed {
            if *album_id == Some(1001) {
                apply_album_detail(
                    cand,
                    DeezerAlbumDetail {
                        release_date: Some("2014-01-01".into()),
                        nb_tracks: Some(40),
                        record_type: Some("compile".into()),
                        cover_xl: None,
                        cover_big: None,
                        artist: Some(DeezerArtist {
                            name: Some("Various Artists".into()),
                        }),
                        genres: None,
                    },
                    "Lady Gaga Do What U Want",
                );
            } else if *album_id == Some(2002) {
                apply_album_detail(
                    cand,
                    DeezerAlbumDetail {
                        release_date: Some("2013-11-06".into()),
                        nb_tracks: Some(15),
                        record_type: Some("album".into()),
                        cover_xl: None,
                        cover_big: None,
                        artist: Some(DeezerArtist {
                            name: Some("Lady Gaga".into()),
                        }),
                        genres: None,
                    },
                    "Lady Gaga Do What U Want",
                );
            }
        }
        parsed.sort_by(|a, b| {
            b.1.confidence_score
                .total_cmp(&a.1.confidence_score)
                .then_with(|| a.1.is_compilation.cmp(&b.1.is_compilation))
        });

        assert_eq!(parsed[0].1.album, "ARTPOP");
        assert_eq!(parsed[0].1.album_artist, "Lady Gaga");
        assert!(!parsed[0].1.is_compilation);
        assert!(parsed[0].1.confidence_score > parsed[1].1.confidence_score + 0.2);

        // Un "Best of" mono-artiste en record_type=compile ne doit JAMAIS devenir Various Artists
        let mut best_of_cand = parsed[0].1.clone();
        best_of_cand.album = "Best of Lady Gaga".to_string();
        apply_album_detail(
            &mut best_of_cand,
            DeezerAlbumDetail {
                release_date: Some("2020-01-01".into()),
                nb_tracks: Some(20),
                record_type: Some("compile".into()),
                cover_xl: None,
                cover_big: None,
                artist: Some(DeezerArtist {
                    name: Some("Lady Gaga".into()),
                }),
                genres: None,
            },
            "Lady Gaga Do What U Want",
        );
        assert_eq!(best_of_cand.album_artist, "Lady Gaga");
        assert!(!best_of_cand.is_compilation);
    }

    #[test]
    fn enriches_deezer_candidate_from_track_detail_endpoint_json() {
        let search_json = r#"{
            "data": [
                {
                    "id": 261012345,
                    "title": "Chulo pt.2 (feat. Tokischa & Young Miko)",
                    "duration": 219,
                    "artist": { "name": "Bad Gyal" },
                    "album": {
                        "id": 53012345,
                        "title": "La Joia",
                        "cover_big": "https://cdn-images.dzcdn.net/images/cover/abc/500x500.jpg"
                    }
                }
            ]
        }"#;

        let mut items = parse_deezer_search_items(search_json, "Bad Gyal Chulo pt.2")
            .expect("valid search json");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].track_id, Some(261012345));
        assert_eq!(items[0].candidate.track_number, None);
        assert_eq!(items[0].candidate.disc_number, None);

        let track_detail_json = r#"{
            "id": 261012345,
            "title": "Chulo pt.2 (feat. Tokischa & Young Miko)",
            "duration": 219,
            "bpm": 98.4,
            "track_position": 7,
            "disk_number": 1,
            "release_date": "2024-01-26",
            "artist": { "name": "Bad Gyal" },
            "album": {
                "id": 53012345,
                "title": "La Joia",
                "cover_xl": "https://cdn-images.dzcdn.net/images/cover/abc/1000x1000-000000-80-0-0.jpg",
                "record_type": "album",
                "artist": { "name": "Bad Gyal" }
            }
        }"#;

        let detail = parse_deezer_track_detail_json(track_detail_json).expect("valid detail");
        apply_track_detail(&mut items[0].candidate, detail);

        let cand = &items[0].candidate;
        assert_eq!(cand.track_number, Some(7));
        assert_eq!(cand.disc_number, Some(1));
        assert_eq!(cand.album_artist, "Bad Gyal");
        assert_eq!(cand.bpm, Some(98));
        assert_eq!(cand.year, Some(2024));
        assert_eq!(cand.release_type, Some(ReleaseType::Album));
        assert!(cand.artwork_url.as_deref().unwrap().contains("1000x1000"));
    }

    #[tokio::test]
    async fn caps_deezer_enrichment_to_top_3_and_caches_album_and_track_ids_across_tracks() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let track_cache: TrackDetailCache = std::sync::Mutex::new(HashMap::new());
        let album_cache: AlbumDetailCache = std::sync::Mutex::new(HashMap::new());
        let track_calls = AtomicUsize::new(0);
        let album_calls = AtomicUsize::new(0);

        let make_item = |tid: u64, aid: u64, title: &str| DeezerSearchItem {
            track_id: Some(tid),
            album_id: Some(aid),
            candidate: TrackCandidate {
                title: title.to_string(),
                artist: "Bad Gyal".to_string(),
                album_artist: "Bad Gyal".to_string(),
                album: "Más Cara".to_string(),
                track_number: None,
                track_total: None,
                disc_number: None,
                disc_total: None,
                year: None,
                genre: None,
                artwork_url: None,
                is_compilation: false,
                storefront: "Deezer".to_string(),
                confidence_score: 0.90,
                source: Some(MetadataSource::Deezer),
                platform: Some("Deezer".to_string()),
                duration_secs: Some(200),
                bpm: None,
                release_type: None,
                album_id: Some(aid.to_string()),
            },
        };

        // 1. 6 candidats retournés par une recherche : au plus 3 (top 3 max) doivent être enrichis
        let mut batch_one = vec![
            make_item(101, 5000, "Track 1"),
            make_item(102, 5001, "Track 2"),
            make_item(103, 5002, "Track 3"),
            make_item(104, 5003, "Track 4"),
            make_item(105, 5004, "Track 5"),
            make_item(106, 5005, "Track 6"),
        ];

        enrich_parsed_items_with_caches(
            &mut batch_one,
            "Bad Gyal Track",
            &track_cache,
            &album_cache,
            |tid| {
                track_calls.fetch_add(1, Ordering::SeqCst);
                async move {
                    Some(DeezerTrackDetail {
                        id: Some(tid),
                        title: None,
                        duration: Some(200),
                        bpm: Some(115.0),
                        track_position: Some((tid - 100) as u32),
                        disk_number: Some(1),
                        release_date: Some("2026-01-01".into()),
                        artist: None,
                        album: None,
                    })
                }
            },
            |_aid| {
                album_calls.fetch_add(1, Ordering::SeqCst);
                async {
                    Some(DeezerAlbumDetail {
                        release_date: Some("2026-01-01".into()),
                        nb_tracks: Some(15),
                        record_type: Some("album".into()),
                        cover_xl: Some("https://cdn.dzcdn.net/1000x1000.jpg".into()),
                        cover_big: None,
                        artist: Some(DeezerArtist {
                            name: Some("Bad Gyal".into()),
                        }),
                        genres: None,
                    })
                }
            },
        )
        .await;

        assert_eq!(track_calls.load(Ordering::SeqCst), MAX_ENRICHED_CANDIDATES);
        assert_eq!(album_calls.load(Ordering::SeqCst), MAX_ENRICHED_CANDIDATES);

        // 2. 15 pistes suivantes partageant le MÊME `album_id = 5000` (déjà en cache) + 1 `track_id = 101` déjà en cache :
        //    -> 0 nouvel appel `/album/5000`, et 0 nouvel appel `/track/101` !
        let prev_album_calls = album_calls.load(Ordering::SeqCst);
        let prev_track_calls = track_calls.load(Ordering::SeqCst);

        for i in 0..15u64 {
            let tid = if i == 0 { 101 } else { 200 + i };
            let mut single = vec![make_item(tid, 5000, &format!("Track {i}"))];
            enrich_parsed_items_with_caches(
                &mut single,
                "Bad Gyal Track",
                &track_cache,
                &album_cache,
                |id| {
                    track_calls.fetch_add(1, Ordering::SeqCst);
                    async move {
                        Some(DeezerTrackDetail {
                            id: Some(id),
                            title: None,
                            duration: Some(200),
                            bpm: None,
                            track_position: Some((i + 1) as u32),
                            disk_number: Some(1),
                            release_date: Some("2026-01-01".into()),
                            artist: None,
                            album: None,
                        })
                    }
                },
                |_aid| {
                    album_calls.fetch_add(1, Ordering::SeqCst);
                    async { None }
                },
            )
            .await;

            assert_eq!(single[0].candidate.album_artist, "Bad Gyal");
            assert_eq!(single[0].candidate.track_total, Some(15));
            assert_eq!(single[0].candidate.release_type, Some(ReleaseType::Album));
        }

        // L'album 5000 a été servi 15 fois depuis le cache mémoire (0 nouvel appel réseau)
        assert_eq!(album_calls.load(Ordering::SeqCst), prev_album_calls);
        // 14 nouvelles pistes + 1 piste (101) déjà en cache = exactement +14 appels /track/{id}
        assert_eq!(track_calls.load(Ordering::SeqCst), prev_track_calls + 14);
    }

    #[test]
    fn parses_deezer_album_tracklist_including_special_symbol_titles() {
        let json = r#"{
            "id": 999123,
            "title": "DISCO INFERNO",
            "release_date": "2024-06-01",
            "nb_tracks": 2,
            "record_type": "album",
            "cover_xl": "https://cdn.example.com/1000x1000.jpg",
            "artist": { "name": "LinLin" },
            "genres": { "data": [{ "name": "Electronic" }] },
            "tracks": {
                "data": [
                    { "title": "+", "duration": 182, "track_position": 2, "disk_number": 1, "artist": { "name": "LinLin" } },
                    { "title": "Intro", "duration": 95, "track_position": 1, "disk_number": 1, "artist": { "name": "LinLin" } }
                ]
            }
        }"#;

        let res = parse_deezer_album_tracklist_json(json).expect("valid album json");
        assert_eq!(res.album, "DISCO INFERNO");
        assert_eq!(res.album_artist, "LinLin");
        assert_eq!(res.tracks.len(), 2);
        assert_eq!(res.tracks[0].track_number, Some(1));
        assert_eq!(res.tracks[0].title, "Intro");
        assert_eq!(res.tracks[1].track_number, Some(2));
        assert_eq!(res.tracks[1].title, "+");
        assert_eq!(res.tracks[1].disc_number, Some(1));
        assert_eq!(res.tracks[1].album_id.as_deref(), Some("999123"));
    }
}
