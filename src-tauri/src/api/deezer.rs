//! Client API publique Deezer (sans clé API).
//!
//! Utilise `https://api.deezer.com/search` pour la recherche de pistes et
//! `/album/{id}` pour enrichir l'année de sortie, le genre et `album_artist`.

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use reqwest::Client;
use serde::Deserialize;
use tokio::sync::Mutex;

use crate::models::{MetadataSource, TrackCandidate};
use crate::tagger::rules::{
    RawMetadataInput, album_release_score_adjustment, extract_primary_artist,
    is_compilation_artist_value, normalize_album_name, normalize_for_match,
    normalize_track_metadata,
};

const DEEZER_SEARCH_URL: &str = "https://api.deezer.com/search";
const DEEZER_ALBUM_URL: &str = "https://api.deezer.com/album";
const DEEZER_TIMEOUT_SECS: u64 = 12;
const DEEZER_MIN_GAP_MS: u64 = 350;
const MAX_DEEZER_CANDIDATES: usize = 6;

#[derive(Debug, Deserialize)]
struct DeezerSearchResponse {
    #[serde(default)]
    data: Vec<DeezerTrack>,
}

#[derive(Debug, Deserialize)]
struct DeezerTrack {
    title: Option<String>,
    duration: Option<u64>,
    bpm: Option<f32>,
    track_position: Option<u32>,
    disk_number: Option<u32>,
    artist: Option<DeezerArtist>,
    album: Option<DeezerAlbum>,
}

#[derive(Debug, Deserialize)]
struct DeezerArtist {
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DeezerAlbum {
    id: Option<u64>,
    title: Option<String>,
    cover_xl: Option<String>,
    cover_big: Option<String>,
    release_date: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DeezerAlbumDetail {
    release_date: Option<String>,
    nb_tracks: Option<u32>,
    record_type: Option<String>,
    artist: Option<DeezerArtist>,
    genres: Option<DeezerGenresEnvelope>,
}

#[derive(Debug, Deserialize)]
struct DeezerGenresEnvelope {
    #[serde(default)]
    data: Vec<DeezerGenre>,
}

#[derive(Debug, Deserialize)]
struct DeezerGenre {
    name: Option<String>,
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

fn apply_album_detail(cand: &mut TrackCandidate, detail: DeezerAlbumDetail, query: &str) {
    if cand.year.is_none() {
        cand.year = extract_year(detail.release_date.as_deref());
    }
    if cand.track_total.is_none() {
        cand.track_total = detail.nb_tracks;
    }

    let mut col_artist_for_score: Option<String> = None;
    let mut is_single_artist_compile = false;

    if let Some(alb_artist) = detail
        .artist
        .and_then(|a| a.name)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        if is_compilation_artist_value(&alb_artist) {
            cand.is_compilation = true;
            cand.album_artist = "Various Artists".to_string();
            col_artist_for_score = Some("Various Artists".to_string());
        } else {
            let primary = extract_primary_artist(&alb_artist);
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
            cand.album = normalize_album_name(Some(&suffixed), &cand.title, cand.track_total);
        } else if rec_type.eq_ignore_ascii_case("single") {
            let suffixed = format!("{} - Single", cand.album);
            cand.album = normalize_album_name(Some(&suffixed), &cand.title, cand.track_total);
        } else if rec_type.eq_ignore_ascii_case("compile") && !cand.is_compilation {
            // Compilation rétrospective d'un seul artiste (ex. "Best of Lady Gaga") :
            // conserve l'artiste principal (jamais Various Artists), mais légère pénalité face à un album studio.
            is_single_artist_compile = true;
        }
    }

    if cand.genre.is_none() {
        cand.genre = detail
            .genres
            .and_then(|g| g.data.into_iter().next())
            .and_then(|g| g.name)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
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

fn sort_deezer_candidates(parsed: &mut [(Option<u64>, TrackCandidate)]) {
    parsed.sort_by(|a, b| {
        b.1.confidence_score
            .total_cmp(&a.1.confidence_score)
            .then_with(|| a.1.is_compilation.cmp(&b.1.is_compilation))
    });
}

/// Parse la réponse JSON de `/search` Deezer et retourne `(album_id, TrackCandidate)` triés par pertinence.
pub fn parse_deezer_search_json(
    json: &str,
    query: &str,
) -> Result<Vec<(Option<u64>, TrackCandidate)>, String> {
    let envelope: DeezerSearchResponse =
        serde_json::from_str(json).map_err(|err| format!("Réponse JSON Deezer invalide : {err}"))?;

    let mut parsed = Vec::new();
    for track in envelope.data {
        let Some(raw_title) = track.title.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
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
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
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
            title: raw_title.to_string(),
            artist: raw_artist.to_string(),
            collection_artist: None,
            album: raw_album,
            track_number: track.track_position,
            track_total: None,
            disc_number: track.disk_number,
            disc_total: None,
            year,
            genre: None,
            artwork_url,
            is_compilation: false,
            source: MetadataSource::Deezer,
        });

        let score = score_candidate(
            query,
            &normalized.artist,
            &normalized.title,
            Some(&normalized.album),
            None,
            normalized.is_compilation,
        );
        parsed.push((
            album_id,
            TrackCandidate {
                title: normalized.title,
                artist: normalized.artist,
                album_artist: normalized.album_artist,
                album: normalized.album,
                track_number: normalized.track_number,
                track_total: normalized.track_total,
                disc_number: normalized.disc_number,
                disc_total: normalized.disc_total,
                year: normalized.year,
                genre: normalized.genre,
                artwork_url: normalized.artwork_url,
                is_compilation: normalized.is_compilation,
                storefront: "Deezer".to_string(),
                confidence_score: score,
                source: Some(MetadataSource::Deezer),
                platform: Some("Deezer".to_string()),
                duration_secs: track.duration.filter(|&d| d > 0),
                bpm: parse_valid_bpm(track.bpm),
            },
        ));
    }

    sort_deezer_candidates(&mut parsed);
    parsed.truncate(MAX_DEEZER_CANDIDATES);
    Ok(parsed)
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

/// Recherche publique Deezer (`https://api.deezer.com/search`) avec enrichissement album sur les meilleurs résultats.
pub async fn search_candidates(raw_query: &str) -> Result<Vec<TrackCandidate>, String> {
    let cleaned = raw_query.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.is_empty() {
        return Ok(Vec::new());
    }

    let client = http_client()?;
    enforce_rate_limit().await;

    let response = client
        .get(DEEZER_SEARCH_URL)
        .query(&[("q", cleaned.as_str()), ("limit", "8")])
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

    let mut parsed = parse_deezer_search_json(&body, &cleaned)?;

    // Enrichit les meilleurs candidats via /album/{id} (année, genre, album_artist, track_total)
    // et poursuit jusqu'à 4 candidats si l'un des premiers s'avère être une compilation Various Artists.
    let mut enriched_count = 0usize;
    let mut saw_compilation = false;
    for (album_id_opt, cand) in parsed.iter_mut() {
        let max_to_enrich = if saw_compilation { 4 } else { 2 };
        if enriched_count >= max_to_enrich {
            break;
        }
        if let Some(album_id) = *album_id_opt
            && let Some(detail) = fetch_album_detail(album_id).await
        {
            enriched_count += 1;
            apply_album_detail(cand, detail, &cleaned);
            if cand.is_compilation {
                saw_compilation = true;
            }
        }
    }

    // Re-trier après enrichissement pour que les compilations Various Artists reculent derrière les albums studio.
    sort_deezer_candidates(&mut parsed);

    Ok(parsed.into_iter().map(|(_, cand)| cand).collect())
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
                        artist: Some(DeezerArtist {
                            name: Some("Lady Gaga".into()),
                        }),
                        genres: None,
                    },
                    "Lady Gaga Do What U Want",
                );
            }
        }
        sort_deezer_candidates(&mut parsed);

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
}
