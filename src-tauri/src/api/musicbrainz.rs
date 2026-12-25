//! Client API MusicBrainz (sans clé API) + Cover Art Archive.
//!
//! Respecte strictement le rate-limit MusicBrainz (1 requête/seconde) et envoie
//! le header `User-Agent: TagCrate/0.6.1`.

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
    is_compilation_artist_value, looks_like_artist_retrospective_album,
    looks_like_multi_artist_compilation_album, normalize_for_match, normalize_track_metadata,
};

const MUSICBRAINZ_RECORDING_URL: &str = "https://musicbrainz.org/ws/2/recording/";
const COVER_ART_ARCHIVE_BASE: &str = "https://coverartarchive.org/release";
const MB_USER_AGENT: &str = concat!("TagCrate/", env!("CARGO_PKG_VERSION"), " (https://github.com/Justinbdna/tagcrate)");
const MB_TIMEOUT_SECS: u64 = 12;
const MB_RATE_LIMIT_MS: u64 = 1050;
const MAX_MB_CANDIDATES: usize = 6;

#[derive(Debug, Deserialize)]
struct MbSearchResponse {
    #[serde(default)]
    recordings: Vec<MbRecording>,
}

#[derive(Debug, Deserialize)]
struct MbRecording {
    title: Option<String>,
    length: Option<u64>,
    score: Option<u32>,
    #[serde(rename = "artist-credit", default)]
    artist_credit: Vec<MbArtistCredit>,
    #[serde(default)]
    releases: Vec<MbRelease>,
    #[serde(default)]
    tags: Vec<MbTag>,
}

#[derive(Debug, Deserialize)]
struct MbArtistCredit {
    name: Option<String>,
    joinphrase: Option<String>,
    artist: Option<MbArtist>,
}

#[derive(Debug, Deserialize)]
struct MbArtist {
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct MbReleaseGroup {
    #[serde(rename = "primary-type")]
    primary_type: Option<String>,
    #[serde(rename = "secondary-types", default)]
    secondary_types: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct MbMedia {
    position: Option<u32>,
    #[serde(rename = "track-count")]
    track_count: Option<u32>,
    #[serde(default)]
    track: Vec<MbMediaTrack>,
}

#[derive(Debug, Deserialize)]
struct MbMediaTrack {
    number: Option<String>,
}

#[derive(Debug, Deserialize)]
struct MbRelease {
    id: Option<String>,
    title: Option<String>,
    status: Option<String>,
    date: Option<String>,
    #[serde(rename = "track-count")]
    track_count: Option<u32>,
    #[serde(rename = "artist-credit", default)]
    artist_credit: Vec<MbArtistCredit>,
    #[serde(rename = "release-group")]
    release_group: Option<MbReleaseGroup>,
    #[serde(default)]
    media: Vec<MbMedia>,
}

#[derive(Debug, Deserialize)]
struct MbTag {
    name: Option<String>,
    count: Option<i32>,
}

fn http_client() -> Result<&'static Client, String> {
    static CLIENT: OnceLock<Result<Client, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            Client::builder()
                .user_agent(MB_USER_AGENT)
                .timeout(Duration::from_secs(MB_TIMEOUT_SECS))
                .build()
                .map_err(|err| {
                    format!("Impossible d'initialiser le client HTTP MusicBrainz : {err}")
                })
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
        let min_gap = Duration::from_millis(MB_RATE_LIMIT_MS);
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

fn join_artist_credits(credits: &[MbArtistCredit]) -> Option<String> {
    let mut out = String::new();
    for credit in credits {
        let name = credit
            .name
            .as_deref()
            .or_else(|| credit.artist.as_ref().and_then(|a| a.name.as_deref()))
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(n) = name {
            out.push_str(n);
            if let Some(join) = credit.joinphrase.as_deref() {
                out.push_str(join);
            }
        }
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn best_tag_genre(tags: &[MbTag]) -> Option<String> {
    tags.iter()
        .filter_map(|t| {
            let name = t.name.as_deref()?.trim();
            if name.is_empty() {
                return None;
            }
            Some((t.count.unwrap_or(0), name))
        })
        .max_by_key(|(count, _)| *count)
        .map(|(_, name)| name.to_string())
}

fn score_mb_release(release: &MbRelease, primary_artist: &str) -> i32 {
    let mut score = 0i32;
    let rel_artist = join_artist_credits(&release.artist_credit);
    let title = release.title.as_deref().unwrap_or("");
    let is_va_artist = rel_artist
        .as_deref()
        .is_some_and(is_compilation_artist_value);

    let secondary_types: Vec<String> = release
        .release_group
        .as_ref()
        .map(|rg| {
            rg.secondary_types
                .iter()
                .map(|s| s.to_ascii_lowercase())
                .collect()
        })
        .unwrap_or_default();
    let is_rg_compilation = secondary_types.iter().any(|s| s == "compilation");
    let is_rg_soundtrack = secondary_types.iter().any(|s| s == "soundtrack");

    if is_va_artist || looks_like_multi_artist_compilation_album(title, primary_artist) {
        score -= 80;
    } else {
        score += 30;
    }

    if is_rg_compilation {
        score -= if is_va_artist { 40 } else { 18 };
    } else if is_rg_soundtrack && is_va_artist {
        score -= 30;
    } else if let Some(primary_type) = release
        .release_group
        .as_ref()
        .and_then(|rg| rg.primary_type.as_deref())
        && matches!(
            primary_type.to_ascii_lowercase().as_str(),
            "album" | "ep" | "single"
        )
        && secondary_types.is_empty()
    {
        score += 25;
    }

    if looks_like_artist_retrospective_album(title) {
        score -= 10;
    }

    if release
        .status
        .as_deref()
        .is_some_and(|s| s.eq_ignore_ascii_case("official"))
    {
        score += 12;
    }

    if release.date.is_some() && release.id.is_some() {
        score += 10;
    }

    score
}

fn select_best_release<'a>(releases: &'a [MbRelease], primary_artist: &str) -> Option<&'a MbRelease> {
    releases
        .iter()
        .max_by_key(|r| score_mb_release(r, primary_artist))
}

fn score_mb_candidate(
    query: &str,
    artist: &str,
    title: &str,
    album: Option<&str>,
    collection_artist: Option<&str>,
    is_compilation: bool,
    api_score: Option<u32>,
) -> f32 {
    let api_norm = api_score.map(|s| (s as f32 / 100.0).clamp(0.0, 1.0));
    let norm_query = normalize_for_match(query);
    let norm_cand = normalize_for_match(&format!("{artist} {title}"));
    let base = if norm_query.is_empty() || norm_cand.is_empty() {
        api_norm.unwrap_or(0.5)
    } else {
        let q_tokens: Vec<&str> = norm_query.split_whitespace().collect();
        let c_tokens: Vec<&str> = norm_cand.split_whitespace().collect();
        let matched = q_tokens
            .iter()
            .filter(|tok| c_tokens.contains(tok))
            .count();
        let recall = matched as f32 / q_tokens.len().max(1) as f32;
        match api_norm {
            Some(a) => a * 0.55 + recall * 0.45,
            None => recall,
        }
        .clamp(0.35, 0.95)
    };

    let primary = extract_primary_artist(artist);
    let adj = album_release_score_adjustment(collection_artist, album, &primary, is_compilation);
    (base + adj).clamp(0.15, 0.95)
}

fn map_mb_release_type(release: Option<&MbRelease>, is_compilation: bool) -> ReleaseType {
    if let Some(rg) = release.and_then(|r| r.release_group.as_ref()) {
        let secondary: Vec<String> = rg
            .secondary_types
            .iter()
            .map(|s| s.to_ascii_lowercase())
            .collect();
        if secondary.iter().any(|s| s == "soundtrack") {
            return ReleaseType::Soundtrack;
        }
        if secondary.iter().any(|s| s == "live") {
            return ReleaseType::Live;
        }
        if secondary.iter().any(|s| s == "compilation") && is_compilation {
            return ReleaseType::Compilation;
        }
        if let Some(primary) = rg.primary_type.as_deref() {
            match primary.to_ascii_lowercase().as_str() {
                "album" => return ReleaseType::Album,
                "single" => return ReleaseType::Single,
                "ep" => return ReleaseType::Ep,
                _ => {}
            }
        }
    }
    if is_compilation {
        ReleaseType::Compilation
    } else {
        ReleaseType::Album
    }
}

/// Parse la réponse JSON de `/ws/2/recording/` MusicBrainz en candidats normalisés.
pub fn parse_musicbrainz_json(json: &str, query: &str) -> Result<Vec<TrackCandidate>, String> {
    let payload: MbSearchResponse = serde_json::from_str(json)
        .map_err(|err| format!("Réponse JSON MusicBrainz invalide : {err}"))?;

    let mut candidates = Vec::new();
    for rec in payload.recordings {
        let Some(raw_title) = rec.title.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(raw_artist) = join_artist_credits(&rec.artist_credit) else {
            continue;
        };

        let primary_artist = extract_primary_artist(&raw_artist);
        let best_release = select_best_release(&rec.releases, &primary_artist);

        let raw_album = best_release
            .and_then(|r| r.title.as_deref())
            .map(|s| to_nfc(s.trim()))
            .filter(|s| !s.is_empty());
        let release_collection_artist = best_release
            .and_then(|r| join_artist_credits(&r.artist_credit))
            .map(|s| to_nfc(&s));
        let year = best_release.and_then(|r| extract_year(r.date.as_deref()));

        let first_media = best_release.and_then(|r| r.media.first());
        let track_number = first_media
            .and_then(|m| m.track.first())
            .and_then(|t| t.number.as_deref())
            .and_then(|num| num.trim().parse::<u32>().ok())
            .filter(|&n| n > 0);
        let track_total = first_media
            .and_then(|m| m.track_count)
            .or_else(|| best_release.and_then(|r| r.track_count))
            .filter(|&n| n > 0);
        let disc_number = first_media.and_then(|m| m.position).filter(|&n| n > 0);
        let disc_total = best_release
            .map(|r| r.media.len() as u32)
            .filter(|&n| n > 1);

        let artwork_url = best_release
            .and_then(|r| r.id.as_deref())
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(|id| format!("{COVER_ART_ARCHIVE_BASE}/{id}/front-1200"));
        let genre = best_tag_genre(&rec.tags).and_then(|g| clean_genre(Some(&g)));
        let duration_secs = rec.length.map(|ms| ms / 1000).filter(|&s| s > 0);

        let normalized = normalize_track_metadata(RawMetadataInput {
            title: to_nfc(raw_title),
            artist: to_nfc(&raw_artist),
            collection_artist: release_collection_artist.clone(),
            album: raw_album,
            track_number,
            track_total,
            disc_number,
            disc_total,
            year,
            genre,
            artwork_url,
            is_compilation: false,
            source: MetadataSource::MusicBrainz,
        });

        let release_type = map_mb_release_type(best_release, normalized.is_compilation);

        let score = score_mb_candidate(
            query,
            &normalized.artist,
            &normalized.title,
            Some(&normalized.album),
            release_collection_artist.as_deref(),
            normalized.is_compilation,
            rec.score,
        );
        candidates.push(TrackCandidate {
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
            storefront: "MusicBrainz".to_string(),
            confidence_score: score,
            source: Some(MetadataSource::MusicBrainz),
            platform: Some("MusicBrainz".to_string()),
            duration_secs,
            bpm: None,
            release_type: Some(release_type),
            album_id: best_release.and_then(|r| r.id.clone()),
        });
    }

    candidates.sort_by(|a, b| b.confidence_score.total_cmp(&a.confidence_score));
    candidates.truncate(MAX_MB_CANDIDATES);
    Ok(candidates)
}

/// Recherche structurée MusicBrainz pour Tier 2 (OST Nintendo/PSP & pressages CD).
/// Si la requête principale ne remonte rien et qu'un `album_hint` local existe (ex. OST de jeu),
/// tente une recherche ciblée `recording:"<titre>" AND release:"<album>"`.
pub async fn search_candidates_for_query(
    query: &NormalizedQuery,
) -> Result<Vec<TrackCandidate>, String> {
    let mut results = search_candidates(&query.api_query).await?;
    if results.is_empty()
        && let Some(album_hint) = query.album_hint.as_deref()
        && !query.clean_title.trim().is_empty()
    {
        let escaped_title = query.clean_title.replace('"', "");
        let escaped_album = album_hint.replace('"', "");
        let structured = format!("recording:\"{escaped_title}\" AND release:\"{escaped_album}\"");
        if let Ok(ost_hits) = search_candidates(&structured).await {
            results = ost_hits;
        }
    }
    Ok(results)
}

/// Recherche MusicBrainz avec délai anti-rate-limit (1s) et pochettes Cover Art Archive.
pub async fn search_candidates(raw_query: &str) -> Result<Vec<TrackCandidate>, String> {
    let cleaned = raw_query.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.is_empty() {
        return Ok(Vec::new());
    }

    let client = http_client()?;
    enforce_rate_limit().await;

    let response = client
        .get(MUSICBRAINZ_RECORDING_URL)
        .query(&[("query", cleaned.as_str()), ("fmt", "json"), ("limit", "6")])
        .send()
        .await
        .map_err(|err| format!("Erreur réseau MusicBrainz : {err}"))?;

    if !response.status().is_success() {
        return Err(format!(
            "API MusicBrainz a répondu avec le statut HTTP {}",
            response.status()
        ));
    }

    let body = response
        .text()
        .await
        .map_err(|err| format!("Impossible de lire la réponse MusicBrainz : {err}"))?;

    parse_musicbrainz_json(&body, &cleaned)
}

#[derive(Debug, Deserialize)]
struct MbReleaseDetailResponse {
    id: Option<String>,
    title: Option<String>,
    date: Option<String>,
    #[serde(rename = "artist-credit", default)]
    artist_credit: Vec<MbArtistCredit>,
    #[serde(default)]
    media: Vec<MbReleaseDetailMedia>,
}

#[derive(Debug, Deserialize)]
struct MbReleaseDetailMedia {
    position: Option<u32>,
    #[serde(rename = "track-count")]
    track_count: Option<u32>,
    #[serde(default)]
    tracks: Vec<MbReleaseDetailTrack>,
}

#[derive(Debug, Deserialize)]
struct MbReleaseDetailTrack {
    number: Option<String>,
    position: Option<u32>,
    title: Option<String>,
    length: Option<u64>,
    #[serde(rename = "artist-credit", default)]
    artist_credit: Vec<MbArtistCredit>,
}

pub fn parse_musicbrainz_release_tracklist_json(
    json: &str,
) -> Result<AlbumTracklistResult, String> {
    let payload: MbReleaseDetailResponse = serde_json::from_str(json)
        .map_err(|err| format!("Réponse JSON release MusicBrainz invalide : {err}"))?;

    let album_title = payload
        .title
        .as_deref()
        .map(|s| to_nfc(s.trim()))
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Release MusicBrainz sans titre.".to_string())?;
    let raw_album_artist = join_artist_credits(&payload.artist_credit)
        .map(|s| to_nfc(&s))
        .unwrap_or_default();
    let is_comp = is_compilation_artist_value(&raw_album_artist);
    let album_artist = if is_comp {
        "Various Artists".to_string()
    } else {
        raw_album_artist
    };
    let year = extract_year(payload.date.as_deref());
    let release_id = payload.id.clone();
    let artwork_url = release_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(|id| format!("{COVER_ART_ARCHIVE_BASE}/{id}/front-1200"));
    let disc_total = (payload.media.len() as u32).gt(&1).then_some(payload.media.len() as u32);

    let mut tracks = Vec::new();
    for (m_idx, media) in payload.media.into_iter().enumerate() {
        let disc_number = media.position.filter(|&d| d > 0).or(Some((m_idx + 1) as u32));
        let track_total = media
            .track_count
            .filter(|&n| n > 0)
            .or_else(|| (!media.tracks.is_empty()).then_some(media.tracks.len() as u32));

        for (t_idx, tr) in media.tracks.into_iter().enumerate() {
            let Some(raw_title) = tr
                .title
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let raw_artist = join_artist_credits(&tr.artist_credit)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| album_artist.clone());
            let track_number = tr
                .position
                .filter(|&n| n > 0)
                .or_else(|| {
                    tr.number
                        .as_deref()
                        .and_then(|n| n.trim().parse::<u32>().ok())
                        .filter(|&n| n > 0)
                })
                .or(Some((t_idx + 1) as u32));
            let duration_secs = tr.length.map(|ms| ms / 1000).filter(|&s| s > 0);

            let normalized = normalize_track_metadata(RawMetadataInput {
                title: to_nfc(raw_title),
                artist: to_nfc(&raw_artist),
                collection_artist: (!album_artist.is_empty()).then(|| album_artist.clone()),
                album: Some(album_title.clone()),
                track_number,
                track_total,
                disc_number,
                disc_total,
                year,
                genre: None,
                artwork_url: artwork_url.clone(),
                is_compilation: is_comp,
                source: MetadataSource::MusicBrainz,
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
                genre: None,
                artwork_url: normalized.artwork_url,
                is_compilation: normalized.is_compilation,
                storefront: "MusicBrainz".to_string(),
                confidence_score: 0.95,
                source: Some(MetadataSource::MusicBrainz),
                platform: Some("MusicBrainz".to_string()),
                duration_secs,
                bpm: None,
                release_type: Some(if is_comp {
                    ReleaseType::Compilation
                } else {
                    ReleaseType::Album
                }),
                album_id: release_id.clone(),
            });
        }
    }

    tracks.sort_by_key(|t| (t.disc_number.unwrap_or(1), t.track_number.unwrap_or(u32::MAX)));

    Ok(AlbumTracklistResult {
        album: album_title,
        album_artist,
        year,
        genre: None,
        artwork_url,
        source: MetadataSource::MusicBrainz,
        tracks,
    })
}

/// Récupère la tracklist complète d'une release MusicBrainz via `/ws/2/release/{id}?inc=recordings+artist-credits&fmt=json`.
pub async fn fetch_album_tracklist(release_id: &str) -> Result<AlbumTracklistResult, String> {
    let trimmed = release_id.trim();
    if trimmed.is_empty() {
        return Err("Identifiant release MusicBrainz manquant.".to_string());
    }
    let client = http_client()?;
    enforce_rate_limit().await;
    let url = format!("https://musicbrainz.org/ws/2/release/{trimmed}");
    let resp = client
        .get(&url)
        .query(&[("inc", "recordings+artist-credits"), ("fmt", "json")])
        .send()
        .await
        .map_err(|err| format!("Erreur réseau release MusicBrainz : {err}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "API MusicBrainz release a répondu avec le statut HTTP {}",
            resp.status()
        ));
    }
    let body = resp
        .text()
        .await
        .map_err(|err| format!("Impossible de lire la réponse release MusicBrainz : {err}"))?;
    parse_musicbrainz_release_tracklist_json(&body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_musicbrainz_recording_and_builds_cover_art_archive_url() {
        let sample = r#"{
            "recordings": [
                {
                    "title": "Around the World",
                    "length": 429000,
                    "score": 98,
                    "artist-credit": [
                        { "name": "Daft Punk", "artist": { "name": "Daft Punk" } }
                    ],
                    "releases": [
                        {
                            "id": "12345678-aaaa-bbbb-cccc-1234567890ab",
                            "title": "Homework",
                            "date": "1997-01-20",
                            "track-count": 16
                        }
                    ],
                    "tags": [
                        { "name": "french house", "count": 12 },
                        { "name": "electronic", "count": 5 }
                    ]
                }
            ]
        }"#;

        let results = parse_musicbrainz_json(sample, "Daft Punk Around the World")
            .expect("valid musicbrainz json");
        assert_eq!(results.len(), 1);
        let cand = &results[0];
        assert_eq!(cand.artist, "Daft Punk");
        assert_eq!(cand.title, "Around the World");
        assert_eq!(cand.album, "Homework");
        assert_eq!(cand.year, Some(1997));
        assert_eq!(cand.duration_secs, Some(429));
        assert_eq!(cand.source, Some(MetadataSource::MusicBrainz));
        assert_eq!(
            cand.artwork_url.as_deref(),
            Some("https://coverartarchive.org/release/12345678-aaaa-bbbb-cccc-1234567890ab/front-1200")
        );
    }

    #[test]
    fn prefers_artist_studio_release_over_various_artists_compilation() {
        let sample = r#"{
            "recordings": [
                {
                    "title": "The Lady Is a Tramp",
                    "length": 198000,
                    "score": 100,
                    "artist-credit": [
                        { "name": "Tony Bennett", "joinphrase": " & ", "artist": { "name": "Tony Bennett" } },
                        { "name": "Lady Gaga", "artist": { "name": "Lady Gaga" } }
                    ],
                    "releases": [
                        {
                            "id": "va-comp-0001",
                            "title": "NOW That's What I Call Jazz",
                            "status": "Official",
                            "date": "2012-03-01",
                            "track-count": 20,
                            "artist-credit": [
                                { "name": "Various Artists", "artist": { "name": "Various Artists" } }
                            ],
                            "release-group": {
                                "primary-type": "Album",
                                "secondary-types": ["Compilation"]
                            }
                        },
                        {
                            "id": "duets-ii-0002",
                            "title": "Duets II",
                            "status": "Official",
                            "date": "2011-09-20",
                            "track-count": 17,
                            "artist-credit": [
                                { "name": "Tony Bennett", "artist": { "name": "Tony Bennett" } }
                            ],
                            "release-group": {
                                "primary-type": "Album",
                                "secondary-types": []
                            }
                        }
                    ],
                    "tags": [{ "name": "jazz", "count": 10 }]
                }
            ]
        }"#;

        let results = parse_musicbrainz_json(sample, "Tony Bennett The Lady Is a Tramp")
            .expect("valid musicbrainz json");
        assert_eq!(results.len(), 1);
        let cand = &results[0];
        assert_eq!(cand.album, "Duets II");
        assert_eq!(cand.album_artist, "Tony Bennett");
        assert!(!cand.is_compilation);
    }
}
