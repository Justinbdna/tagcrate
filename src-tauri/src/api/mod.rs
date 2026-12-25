//! Cascade de sources de métadonnées multi-sources (`v0.6.2` — Lot 1 : `#84`, `#85`, `#86`).
//!
//! Délègue le pipeline complet aux 4 modules découplés de `crate::identification` :
//! - `normalizer` : Unicode NFC + nettoyage déterministe + `Artiste principal + Titre`
//! - `providers` : **Tier 1 (Deezer #1 + `/track/{id}` → Apple Music #2)** → **Tier 2 (MusicBrainz / Discogs)** → **Tier 3 (YouTube / SoundCloud filtrés ±15 s + mots-clés)**
//! - `scoring` : arbitrage déterministe pur, seuil de rejet dur, `Album > Single` sans dédup croisée, garde-fou live
//! - `merge` : fusion non destructive (zéro écrasement / zéro `"Genre Inconnu"`), `Album Artist` mono-artiste iOS

pub mod apple_music;
pub mod deezer;
pub mod discogs;
pub mod genius;
pub mod musicbrainz;
pub mod ytdlp;

#[cfg(test)]
use std::collections::HashMap;
use std::path::Path;

use crate::identification::normalizer::{
    LocalAlbumContext, build_freeform_normalized_query, build_normalized_query,
};
use crate::identification::providers::{
    CascadePendingEscalation, CascadePipeline, CascadeTier1Outcome, MAX_PIPELINE_CANDIDATES,
};
use crate::identification::scoring::{
    TIER1_CONFIDENCE_THRESHOLD, arbitrate_candidates, filter_tier3_candidates,
};
use crate::models::{
    ExistingTrackTags, LookupStatus, MetadataLookupResult, SearchSource, TrackCandidate,
};
#[cfg(test)]
use crate::models::ReleaseType;
use crate::tagger::rules::detect_protected_keyword;
#[cfg(test)]
use crate::tagger::rules::normalize_for_match;

const MAX_COMBINED_CANDIDATES: usize = MAX_PIPELINE_CANDIDATES;

const PROTECTED_AUTO_CASCADE: &[SearchSource] = &[SearchSource::Youtube, SearchSource::Soundcloud];

/// Ordre officiel `v0.6.2` (#84) : Deezer en #1, Apple Music en #2, puis Tier 2 (MusicBrainz/Discogs)
/// et Tier 3 (YouTube / SoundCloud en dernier recours).
const CLASSIC_AUTO_CASCADE: &[SearchSource] = &[
    SearchSource::Deezer,
    SearchSource::AppleMusic,
    SearchSource::MusicBrainz,
    SearchSource::Discogs,
    SearchSource::Youtube,
    SearchSource::Soundcloud,
];

/// Retourne l'ordre officiel de cascade `Auto` selon que la piste contient un mot-clé protégé ou non.
pub fn auto_cascade_order(is_protected: bool) -> &'static [SearchSource] {
    if is_protected {
        PROTECTED_AUTO_CASCADE
    } else {
        CLASSIC_AUTO_CASCADE
    }
}

/// Fusionne deux listes de candidats sans JAMAIS dédupliquer un `Single` et un `Album` entre eux.
#[cfg(test)]
fn merge_and_rank_candidates(
    existing: Vec<TrackCandidate>,
    incoming: Vec<TrackCandidate>,
    limit: usize,
) -> Vec<TrackCandidate> {
    let mut merged: HashMap<(String, String, Option<ReleaseType>, String), TrackCandidate> =
        HashMap::new();

    for cand in existing.into_iter().chain(incoming) {
        let key = (
            normalize_for_match(&cand.artist),
            normalize_for_match(&cand.title),
            cand.release_type,
            cand.platform
                .clone()
                .unwrap_or_else(|| cand.storefront.clone()),
        );
        match merged.get_mut(&key) {
            Some(prev) if prev.confidence_score >= cand.confidence_score => {}
            Some(prev) => *prev = cand,
            None => {
                merged.insert(key, cand);
            }
        }
    }

    let mut ranked: Vec<TrackCandidate> = merged.into_values().collect();
    ranked.sort_by(|a, b| b.confidence_score.total_cmp(&a.confidence_score));
    ranked.truncate(limit);
    ranked
}

#[cfg(test)]
fn apply_ytdlp_fallback(
    lookup: &mut MetadataLookupResult,
    ytdlp_result: Result<Vec<TrackCandidate>, ytdlp::YtDlpError>,
) {
    match lookup.status {
        LookupStatus::Matched => {}
        LookupStatus::ProtectedVersion => {
            let kw = lookup
                .detected_keyword
                .as_deref()
                .unwrap_or("protégé")
                .to_string();

            match ytdlp_result {
                Ok(cands) if !cands.is_empty() => {
                    lookup.candidates = cands;
                    lookup.reason = Some(format!(
                        "Version protégée (« {kw} ») · Suggestions disponibles"
                    ));
                }
                Ok(_) => {
                    lookup.reason = Some(format!("Version protégée (« {kw} ») · À réviser"));
                }
                Err(ytdlp::YtDlpError::NotInstalled) => {
                    lookup.reason = Some(format!(
                        "Version protégée (« {kw} ») · À réviser (yt-dlp absent)"
                    ));
                }
                Err(_) => {
                    lookup.reason = Some(format!("Version protégée (« {kw} ») · À réviser"));
                }
            }
        }
        LookupStatus::NotFound => match ytdlp_result {
            Ok(yt_cands) if !yt_cands.is_empty() => {
                let existing = std::mem::take(&mut lookup.candidates);
                lookup.candidates =
                    merge_and_rank_candidates(existing, yt_cands, MAX_COMBINED_CANDIDATES);
                lookup.reason = Some("Suggestions disponibles".to_string());
            }
            Ok(_) => {}
            Err(_) => {
                if lookup.candidates.is_empty() {
                    lookup.reason = Some("À réviser".to_string());
                }
            }
        },
    }
}

/// Résultat intermédiaire produit par la file Tier 1 rapide (`Deezer #1` → `Apple Music #2`)
/// lorsqu'une piste doit être escaladée vers Tier 2 (`MusicBrainz`, `Discogs`) / Tier 3 (`yt-dlp`).
#[derive(Debug, Clone)]
pub struct Tier2PendingLookup {
    pub lookup: MetadataLookupResult,
    pub found_sources: Vec<String>,
    pub escalation: Option<CascadePendingEscalation>,
}

/// Issue de la passe Tier 1 rapide.
#[derive(Debug, Clone)]
pub enum Tier1Outcome {
    /// Piste résolue (correspondance fiable ou suggestions déjà au-dessus du seuil de confiance).
    Resolved(Box<MetadataLookupResult>),
    /// Piste protégée (`Live`/`Remix`/…) ou non résolue/sous seuil de confiance — à router vers Tier 2/3.
    EscalateToTier2(Box<Tier2PendingLookup>),
}

/// Détermine si un résultat issu de Tier 1 (`Deezer #1` + `Apple Music #2`) doit basculer vers Tier 2.
pub fn should_escalate_to_tier2(lookup: &MetadataLookupResult) -> bool {
    if lookup.status == LookupStatus::Matched && lookup.metadata.is_some() {
        return false;
    }
    if lookup.query_used.trim().is_empty() {
        return false;
    }
    if lookup.status == LookupStatus::ProtectedVersion {
        return true;
    }
    let top_score = lookup
        .candidates
        .first()
        .map(|c| c.confidence_score)
        .unwrap_or(0.0);
    lookup.candidates.is_empty() || top_score < TIER1_CONFIDENCE_THRESHOLD
}

/// Passe **Tier 1 (Rapide)** avec contexte de cohésion d'album local :
/// `Deezer #1` (avec `/track/{id}`) → `Apple Music #2`.
pub async fn resolve_track_metadata_tier1_with_context(
    source_path: &Path,
    existing: &ExistingTrackTags,
    local_album_context: Option<LocalAlbumContext>,
) -> Result<Tier1Outcome, String> {
    let query = build_normalized_query(source_path, existing, local_album_context);
    let pipeline = CascadePipeline::production(None);

    match pipeline.run_tier1(query, existing.clone()).await? {
        CascadeTier1Outcome::Resolved(lookup) => Ok(Tier1Outcome::Resolved(lookup)),
        CascadeTier1Outcome::Escalate(pending) => Ok(Tier1Outcome::EscalateToTier2(Box::new(
            Tier2PendingLookup {
                lookup: pending.lookup.clone(),
                found_sources: pending.found_sources.clone(),
                escalation: Some(*pending),
            },
        ))),
    }
}

/// Passe **Tier 1 (Rapide)** : `Deezer #1` puis `Apple Music #2`.
pub async fn resolve_track_metadata_tier1(
    source_path: &Path,
    existing: &ExistingTrackTags,
) -> Result<Tier1Outcome, String> {
    resolve_track_metadata_tier1_with_context(source_path, existing, None).await
}

/// Passe **Tier 2 / Tier 3 (OST / Physique / Dernier recours)** :
/// `MusicBrainz` → `Discogs` → `YouTube` / `SoundCloud` (filtrés ±15 s + mots-clés).
pub async fn resolve_track_metadata_tier2(
    pending: Tier2PendingLookup,
    app: Option<&tauri::AppHandle>,
) -> MetadataLookupResult {
    let pipeline = CascadePipeline::production(app.cloned());
    if let Some(escalation) = pending.escalation {
        return pipeline.run_tier2_and_tier3(escalation).await;
    }

    // Repli défensif si un appelant construit `Tier2PendingLookup` sans `escalation`
    let query = build_freeform_normalized_query(&pending.lookup.query_used, None);
    let synthetic = CascadePendingEscalation {
        query,
        existing: ExistingTrackTags::default(),
        raw_candidates: pending.lookup.candidates.clone(),
        lookup: pending.lookup,
        found_sources: pending.found_sources,
    };
    pipeline.run_tier2_and_tier3(synthetic).await
}

/// Résolution unifiée en mode `Auto` (Tier 1 rapide + escalade Tier 2/3 si nécessaire).
pub async fn resolve_track_metadata_with_context(
    source_path: &Path,
    existing: &ExistingTrackTags,
    local_album_context: Option<LocalAlbumContext>,
    app: Option<&tauri::AppHandle>,
) -> Result<MetadataLookupResult, String> {
    match resolve_track_metadata_tier1_with_context(source_path, existing, local_album_context)
        .await?
    {
        Tier1Outcome::Resolved(lookup) => Ok(*lookup),
        Tier1Outcome::EscalateToTier2(pending) => {
            Ok(resolve_track_metadata_tier2(*pending, app).await)
        }
    }
}

/// Résolution unifiée en mode `Auto` (compatibilité descendante).
pub async fn resolve_track_metadata(
    source_path: &Path,
    existing: &ExistingTrackTags,
    app: Option<&tauri::AppHandle>,
) -> Result<MetadataLookupResult, String> {
    resolve_track_metadata_with_context(source_path, existing, None, app).await
}

/// Recherche rapide unifiée pour le sélecteur à 7 options (`Auto`, `Deezer`, `Apple Music`,
/// `YouTube`, `SoundCloud`, `MusicBrainz`, `Discogs`) utilisant le moteur NFC + scoring.
pub async fn search_candidates_by_source(
    source: SearchSource,
    query: &str,
    app: Option<&tauri::AppHandle>,
) -> Result<Vec<TrackCandidate>, String> {
    let normalized = build_freeform_normalized_query(query, None);
    if normalized.api_query.is_empty() {
        return Ok(Vec::new());
    }

    match source {
        SearchSource::Deezer => {
            let raw = deezer::search_candidates_for_query(&normalized).await?;
            let arb = arbitrate_candidates(&normalized, raw.clone(), MAX_COMBINED_CANDIDATES);
            Ok(if !arb.ranked_candidates.is_empty() {
                arb.ranked_candidates
            } else {
                raw
            })
        }
        SearchSource::AppleMusic => {
            let raw = apple_music::search_candidates_for_query(&normalized).await?;
            let arb = arbitrate_candidates(&normalized, raw.clone(), MAX_COMBINED_CANDIDATES);
            Ok(if !arb.ranked_candidates.is_empty() {
                arb.ranked_candidates
            } else {
                raw
            })
        }
        SearchSource::Youtube => ytdlp::search_youtube_filtered(&normalized)
            .await
            .map_err(|err| err.to_string()),
        SearchSource::Soundcloud => ytdlp::search_soundcloud_filtered(&normalized)
            .await
            .map_err(|err| err.to_string()),
        SearchSource::MusicBrainz => musicbrainz::search_candidates_for_query(&normalized).await,
        SearchSource::Discogs => {
            discogs::search_candidates_for_query(&normalized, app, true).await
        }
        SearchSource::Auto => {
            let is_protected = detect_protected_keyword(&normalized.api_query).is_some();
            if is_protected {
                let raw = ytdlp::search_candidates(&normalized.api_query)
                    .await
                    .map_err(|err| err.to_string())?;
                return Ok(filter_tier3_candidates(&normalized, raw));
            }

            let mut pool: Vec<TrackCandidate> = Vec::new();
            let mut last_err: Option<String> = None;

            // Tier 1 : Deezer #1 puis Apple Music #2
            match deezer::search_candidates_for_query(&normalized).await {
                Ok(cands) => pool.extend(cands),
                Err(e) => last_err = Some(e),
            }

            match apple_music::search_candidates_for_query(&normalized).await {
                Ok(cands) => pool.extend(cands),
                Err(e) if pool.is_empty() => last_err = Some(e),
                Err(_) => {}
            }

            let mut arb = arbitrate_candidates(&normalized, pool.clone(), MAX_COMBINED_CANDIDATES);
            let top_score = arb
                .ranked_candidates
                .first()
                .map(|c| c.confidence_score)
                .unwrap_or(0.0);

            // Tier 2 : MusicBrainz -> Discogs si Tier 1 sous seuil
            if arb.ranked_candidates.is_empty() || top_score < TIER1_CONFIDENCE_THRESHOLD {
                if let Ok(cands) = musicbrainz::search_candidates_for_query(&normalized).await {
                    pool.extend(cands);
                }
                if let Ok(cands) =
                    discogs::search_candidates_for_query(&normalized, app, false).await
                {
                    pool.extend(cands);
                }
                arb = arbitrate_candidates(&normalized, pool.clone(), MAX_COMBINED_CANDIDATES);
            }

            // Tier 3 : YouTube (puis SoundCloud si vide) strictement filtrés
            if arb.ranked_candidates.is_empty() {
                match ytdlp::search_youtube_filtered(&normalized).await {
                    Ok(cands) if !cands.is_empty() => {
                        pool.extend(cands);
                        arb = arbitrate_candidates(&normalized, pool, MAX_COMBINED_CANDIDATES);
                    }
                    Ok(_) => {
                        if let Ok(sc_cands) =
                            ytdlp::search_soundcloud_filtered(&normalized).await
                        {
                            pool.extend(sc_cands);
                            arb = arbitrate_candidates(&normalized, pool, MAX_COMBINED_CANDIDATES);
                        }
                    }
                    Err(e) if last_err.is_none() => last_err = Some(e.to_string()),
                    Err(_) => {}
                }
            }

            if arb.ranked_candidates.is_empty()
                && let Some(err) = last_err
            {
                return Err(err);
            }

            Ok(arb.ranked_candidates)
        }
    }
}

/// Récupère la tracklist complète d'un album depuis Deezer, Apple Music ou MusicBrainz
/// avec fallback gracieux sur Deezer/Apple Music si l'identifiant d'album est absent.
pub async fn fetch_album_tracklist(
    source: Option<crate::models::MetadataSource>,
    album_id: Option<&str>,
    album: &str,
    artist: &str,
    storefront: Option<&str>,
) -> Result<crate::models::AlbumTracklistResult, String> {
    use crate::models::MetadataSource;

    match source {
        Some(MetadataSource::Deezer) => {
            deezer::fetch_album_tracklist(album_id, album, artist).await
        }
        Some(MetadataSource::AppleMusic) => {
            apple_music::fetch_album_tracklist(album_id, album, artist, storefront).await
        }
        Some(MetadataSource::MusicBrainz) => {
            if let Some(id) = album_id.filter(|s| !s.trim().is_empty())
                && let Ok(res) = musicbrainz::fetch_album_tracklist(id).await
            {
                return Ok(res);
            }
            match deezer::fetch_album_tracklist(None, album, artist).await {
                Ok(res) => Ok(res),
                Err(_) => apple_music::fetch_album_tracklist(None, album, artist, storefront).await,
            }
        }
        _ => match deezer::fetch_album_tracklist(None, album, artist).await {
            Ok(res) => Ok(res),
            Err(_) => apple_music::fetch_album_tracklist(None, album, artist, storefront).await,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::MetadataSource;

    fn sample_yt_candidate() -> TrackCandidate {
        TrackCandidate {
            title: "Get Lucky (Remix)".to_string(),
            artist: "Daft Punk".to_string(),
            album_artist: "Daft Punk".to_string(),
            album: "Get Lucky (Remix)".to_string(),
            track_number: None,
            track_total: None,
            disc_number: None,
            disc_total: None,
            year: Some(2013),
            genre: None,
            artwork_url: None,
            is_compilation: false,
            storefront: "YouTube".to_string(),
            confidence_score: 0.91,
            source: Some(MetadataSource::YtDlp),
            platform: Some("YouTube".to_string()),
            duration_secs: Some(633),
            bpm: None,
            release_type: Some(ReleaseType::Unknown),
            album_id: None,
        }
    }

    #[test]
    fn enforces_auto_cascade_order_with_deezer_first_and_apple_music_second() {
        assert_eq!(
            auto_cascade_order(true),
            &[SearchSource::Youtube, SearchSource::Soundcloud]
        );
        assert_eq!(
            auto_cascade_order(false),
            &[
                SearchSource::Deezer,
                SearchSource::AppleMusic,
                SearchSource::MusicBrainz,
                SearchSource::Discogs,
                SearchSource::Youtube,
                SearchSource::Soundcloud,
            ]
        );
    }

    #[test]
    fn separates_youtube_and_soundcloud_search_specs_in_ytdlp() {
        let yt = ytdlp::build_search_specs(ytdlp::YtDlpTarget::Youtube, "Daft Punk Remix");
        assert_eq!(yt.len(), 1);
        assert_eq!(yt[0].1, "YouTube");
        assert!(yt[0].0.starts_with("ytsearch"));

        let sc = ytdlp::build_search_specs(ytdlp::YtDlpTarget::Soundcloud, "Daft Punk Remix");
        assert_eq!(sc.len(), 1);
        assert_eq!(sc[0].1, "SoundCloud");
        assert!(sc[0].0.starts_with("scsearch"));
    }

    #[test]
    fn enriches_protected_version_with_ytdlp_or_missing_binary_notice() {
        let mut protected = MetadataLookupResult {
            status: LookupStatus::ProtectedVersion,
            query_used: "Daft Punk Get Lucky Remix".to_string(),
            storefront: None,
            metadata: None,
            candidates: Vec::new(),
            reason: Some("Mot-clé protégé".to_string()),
            detected_keyword: Some("remix".to_string()),
        };

        apply_ytdlp_fallback(&mut protected, Ok(vec![sample_yt_candidate()]));
        assert_eq!(protected.candidates.len(), 1);
        assert_eq!(protected.candidates[0].platform.as_deref(), Some("YouTube"));
        assert!(
            protected
                .reason
                .as_deref()
                .unwrap()
                .contains("Suggestions disponibles")
        );

        let mut missing_bin = MetadataLookupResult {
            status: LookupStatus::ProtectedVersion,
            query_used: "Daft Punk Get Lucky Remix".to_string(),
            storefront: None,
            metadata: None,
            candidates: Vec::new(),
            reason: Some("Mot-clé protégé".to_string()),
            detected_keyword: Some("remix".to_string()),
        };
        apply_ytdlp_fallback(&mut missing_bin, Err(ytdlp::YtDlpError::NotInstalled));
        assert!(missing_bin.candidates.is_empty());
        assert!(missing_bin.reason.as_deref().unwrap().contains("yt-dlp absent"));
    }

    #[test]
    fn routes_tier1_vs_tier2_according_to_status_and_confidence_threshold() {
        let matched = MetadataLookupResult {
            status: LookupStatus::Matched,
            query_used: "Daft Punk One More Time".to_string(),
            storefront: Some("Deezer".to_string()),
            metadata: Some(crate::models::TrackMetadata {
                title: "One More Time".to_string(),
                artist: "Daft Punk".to_string(),
                album_artist: "Daft Punk".to_string(),
                album: "Discovery".to_string(),
                track_number: Some(1),
                track_total: Some(14),
                disc_number: Some(1),
                disc_total: Some(1),
                year: Some(2001),
                genre: Some("Electronic".to_string()),
                artwork_url: None,
                is_compilation: false,
                source: Some(MetadataSource::Deezer),
                lyrics: None,
                synced_lyrics: None,
                bpm: None,
                initial_key: None,
            }),
            candidates: Vec::new(),
            reason: None,
            detected_keyword: None,
        };
        assert!(!should_escalate_to_tier2(&matched));

        let protected = MetadataLookupResult {
            status: LookupStatus::ProtectedVersion,
            query_used: "Daft Punk Get Lucky Remix".to_string(),
            storefront: None,
            metadata: None,
            candidates: vec![sample_yt_candidate(); 2],
            reason: None,
            detected_keyword: Some("remix".to_string()),
        };
        assert!(should_escalate_to_tier2(&protected));

        let mut low_conf_cand = sample_yt_candidate();
        low_conf_cand.confidence_score = 0.62;
        let low_conf = MetadataLookupResult {
            status: LookupStatus::NotFound,
            query_used: "Super Mario 64 Cave Dungeon".to_string(),
            storefront: None,
            metadata: None,
            candidates: vec![low_conf_cand],
            reason: None,
            detected_keyword: None,
        };
        assert!(should_escalate_to_tier2(&low_conf));

        let high_conf = MetadataLookupResult {
            status: LookupStatus::NotFound,
            query_used: "Popular Ambiguous Track".to_string(),
            storefront: None,
            metadata: None,
            candidates: vec![sample_yt_candidate()], // score 0.91 >= 0.78
            reason: None,
            detected_keyword: None,
        };
        assert!(!should_escalate_to_tier2(&high_conf));
    }
}
