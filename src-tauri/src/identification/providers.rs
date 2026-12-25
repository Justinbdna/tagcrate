//! Module 2 : Pipeline d'identification en cascade via trait unifié `MetadataProvider` — Issue #84.
//!
//! Architecture à 3 niveaux :
//! - **Tier 1 (Commercial)** : **Deezer #1** (avec enrichissement obligatoire `/track/{id}` + `/album/{id}`),
//!   puis **Apple Music #2**.
//! - **Tier 2 (OST / Physique)** : **MusicBrainz** puis **Discogs** dès que Tier 1 n'atteint pas le seuil
//!   de confiance (ex. OST Nintendo/PSP, pressages CD).
//! - **Tier 3 (Dernier recours)** : **YouTube** puis **SoundCloud** (optionnel, via `yt-dlp`) strictement
//!   filtrés (écart de durée ≤ ±15 s et seuil minimal de mots-clés communs).

use std::fmt;
use std::future::Future;
use std::pin::Pin;

use crate::api::{apple_music, deezer, discogs, musicbrainz, ytdlp};
use crate::identification::merge::merge_metadata_non_destructively;
use crate::identification::normalizer::NormalizedQuery;
use crate::identification::scoring::{
    TIER1_CONFIDENCE_THRESHOLD, TIER2_RELIABLE_THRESHOLD, arbitrate_candidates,
    filter_tier3_candidates,
};
use crate::models::{
    ExistingTrackTags, LookupStatus, MetadataLookupResult, MetadataSource, ReleaseType,
    SearchSource, TrackCandidate, TrackMetadata,
};

pub const MAX_PIPELINE_CANDIDATES: usize = 6;
const DEEZER_SHORT_CIRCUIT_SCORE: f32 = 0.88;

/// Niveau dans la cascade d'identification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderTier {
    Tier1Commercial,
    Tier2PhysicalOst,
    Tier3Fallback,
}

/// Erreur typée retournée par un provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderError {
    /// Dépendance absente ou clé/token non configuré (ex. `yt-dlp` absent, token Discogs absent).
    Unavailable(String),
    /// Erreur réseau, HTTP ou timeout.
    Transient(String),
}

impl fmt::Display for ProviderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(msg) | Self::Transient(msg) => write!(f, "{msg}"),
        }
    }
}

/// Trait unifié de source de métadonnées (compatible objet pour les tests unitaires avec mocks).
pub trait MetadataProvider: Send + Sync {
    fn source(&self) -> SearchSource;
    fn name(&self) -> &'static str;
    fn tier(&self) -> ProviderTier;
    fn search<'a>(
        &'a self,
        query: &'a NormalizedQuery,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<TrackCandidate>, ProviderError>> + Send + 'a>>;
}

/// Provider Tier 1 #1 : **Deezer** (enrichissement `/track/{id}` + `/album/{id}`).
pub struct DeezerProvider;

impl MetadataProvider for DeezerProvider {
    fn source(&self) -> SearchSource {
        SearchSource::Deezer
    }

    fn name(&self) -> &'static str {
        "Deezer"
    }

    fn tier(&self) -> ProviderTier {
        ProviderTier::Tier1Commercial
    }

    fn search<'a>(
        &'a self,
        query: &'a NormalizedQuery,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<TrackCandidate>, ProviderError>> + Send + 'a>> {
        Box::pin(async move {
            deezer::search_candidates_for_query(query)
                .await
                .map_err(ProviderError::Transient)
        })
    }
}

/// Provider Tier 1 #2 : **Apple Music** (`US -> GB -> FR` + catalogue artiste).
pub struct AppleMusicProvider;

impl MetadataProvider for AppleMusicProvider {
    fn source(&self) -> SearchSource {
        SearchSource::AppleMusic
    }

    fn name(&self) -> &'static str {
        "Apple Music"
    }

    fn tier(&self) -> ProviderTier {
        ProviderTier::Tier1Commercial
    }

    fn search<'a>(
        &'a self,
        query: &'a NormalizedQuery,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<TrackCandidate>, ProviderError>> + Send + 'a>> {
        Box::pin(async move {
            apple_music::search_candidates_for_query(query)
                .await
                .map_err(ProviderError::Transient)
        })
    }
}

/// Provider Tier 2 #1 : **MusicBrainz** (OST Nintendo/PSP, éditions physiques, Cover Art Archive).
pub struct MusicBrainzProvider;

impl MetadataProvider for MusicBrainzProvider {
    fn source(&self) -> SearchSource {
        SearchSource::MusicBrainz
    }

    fn name(&self) -> &'static str {
        "MusicBrainz"
    }

    fn tier(&self) -> ProviderTier {
        ProviderTier::Tier2PhysicalOst
    }

    fn search<'a>(
        &'a self,
        query: &'a NormalizedQuery,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<TrackCandidate>, ProviderError>> + Send + 'a>> {
        Box::pin(async move {
            musicbrainz::search_candidates_for_query(query)
                .await
                .map_err(ProviderError::Transient)
        })
    }
}

/// Provider Tier 2 #2 : **Discogs** (pressages CD/vinyles si `DISCOGS_TOKEN` est configuré).
pub struct DiscogsProvider {
    app: Option<tauri::AppHandle>,
}

impl DiscogsProvider {
    pub fn new(app: Option<tauri::AppHandle>) -> Self {
        Self { app }
    }
}

impl MetadataProvider for DiscogsProvider {
    fn source(&self) -> SearchSource {
        SearchSource::Discogs
    }

    fn name(&self) -> &'static str {
        "Discogs"
    }

    fn tier(&self) -> ProviderTier {
        ProviderTier::Tier2PhysicalOst
    }

    fn search<'a>(
        &'a self,
        query: &'a NormalizedQuery,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<TrackCandidate>, ProviderError>> + Send + 'a>> {
        let app_ref = self.app.clone();
        Box::pin(async move {
            discogs::search_candidates_for_query(query, app_ref.as_ref(), false)
                .await
                .map_err(ProviderError::Transient)
        })
    }
}

/// Provider Tier 3 #1 : **YouTube** via `yt-dlp` avec filtrage strict (±15 s + mots-clés communs).
pub struct YouTubeProvider;

impl MetadataProvider for YouTubeProvider {
    fn source(&self) -> SearchSource {
        SearchSource::Youtube
    }

    fn name(&self) -> &'static str {
        "YouTube"
    }

    fn tier(&self) -> ProviderTier {
        ProviderTier::Tier3Fallback
    }

    fn search<'a>(
        &'a self,
        query: &'a NormalizedQuery,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<TrackCandidate>, ProviderError>> + Send + 'a>> {
        Box::pin(async move {
            ytdlp::search_youtube_filtered(query).await.map_err(|err| match err {
                ytdlp::YtDlpError::NotInstalled => ProviderError::Unavailable(err.to_string()),
                other => ProviderError::Transient(other.to_string()),
            })
        })
    }
}

/// Provider Tier 3 #2 (dernier recours optionnel) : **SoundCloud** via `yt-dlp` filtré (±15 s + mots-clés).
pub struct SoundCloudProvider;

impl MetadataProvider for SoundCloudProvider {
    fn source(&self) -> SearchSource {
        SearchSource::Soundcloud
    }

    fn name(&self) -> &'static str {
        "SoundCloud"
    }

    fn tier(&self) -> ProviderTier {
        ProviderTier::Tier3Fallback
    }

    fn search<'a>(
        &'a self,
        query: &'a NormalizedQuery,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<TrackCandidate>, ProviderError>> + Send + 'a>> {
        Box::pin(async move {
            ytdlp::search_soundcloud_filtered(query).await.map_err(|err| match err {
                ytdlp::YtDlpError::NotInstalled => ProviderError::Unavailable(err.to_string()),
                other => ProviderError::Transient(other.to_string()),
            })
        })
    }
}

/// Convertit un `TrackCandidate` retenu en `TrackMetadata` brut avant fusion non destructive.
pub fn candidate_to_track_metadata(cand: &TrackCandidate) -> TrackMetadata {
    TrackMetadata {
        title: cand.title.clone(),
        artist: cand.artist.clone(),
        album_artist: cand.album_artist.clone(),
        album: cand.album.clone(),
        track_number: cand.track_number,
        track_total: cand.track_total,
        disc_number: cand.disc_number,
        disc_total: cand.disc_total,
        year: cand.year,
        genre: cand.genre.clone(),
        artwork_url: cand.artwork_url.clone(),
        is_compilation: cand.is_compilation,
        source: cand.source.clone().or(Some(MetadataSource::Deezer)),
        lyrics: None,
        synced_lyrics: None,
        bpm: cand.bpm,
        initial_key: None,
    }
}

/// État transmis de la file Tier 1 rapide vers la file Tier 2/3 lente.
#[derive(Debug, Clone)]
pub struct CascadePendingEscalation {
    pub query: NormalizedQuery,
    pub existing: ExistingTrackTags,
    pub lookup: MetadataLookupResult,
    pub raw_candidates: Vec<TrackCandidate>,
    pub found_sources: Vec<String>,
}

/// Issue de la passe Tier 1 rapide (`Deezer #1 -> Apple Music #2`).
#[derive(Debug, Clone)]
pub enum CascadeTier1Outcome {
    Resolved(Box<MetadataLookupResult>),
    Escalate(Box<CascadePendingEscalation>),
}

/// Orchestrateur en cascade injectable (production + tests unitaires mockés).
pub struct CascadePipeline {
    pub tier1: Vec<Box<dyn MetadataProvider>>,
    pub tier2: Vec<Box<dyn MetadataProvider>>,
    pub tier3: Vec<Box<dyn MetadataProvider>>,
}

impl CascadePipeline {
    /// Construit le pipeline officiel de production :
    /// Tier 1 = `[Deezer #1, Apple Music #2]`
    /// Tier 2 = `[MusicBrainz, Discogs]`
    /// Tier 3 = `[YouTube, SoundCloud]`
    pub fn production(app: Option<tauri::AppHandle>) -> Self {
        Self {
            tier1: vec![Box::new(DeezerProvider), Box::new(AppleMusicProvider)],
            tier2: vec![Box::new(MusicBrainzProvider), Box::new(DiscogsProvider::new(app))],
            tier3: vec![Box::new(YouTubeProvider), Box::new(SoundCloudProvider)],
        }
    }

    fn is_rich_deezer_album_match(cand: &TrackCandidate) -> bool {
        cand.source == Some(MetadataSource::Deezer)
            && cand.release_type == Some(ReleaseType::Album)
            && cand.confidence_score >= DEEZER_SHORT_CIRCUIT_SCORE
            && cand.track_number.is_some()
            && cand.artwork_url.is_some()
            && cand.genre.is_some()
    }

    /// Exécute la passe **Tier 1 (Commercial)** : Deezer #1 puis Apple Music #2.
    pub async fn run_tier1(
        &self,
        query: NormalizedQuery,
        existing: ExistingTrackTags,
    ) -> Result<CascadeTier1Outcome, String> {
        // 1. Garde-fou absolu : versions protégées (Live, Remix, Slowed, Instrumental, etc.)
        if let Some(kw) = query.protected_keyword {
            let lookup = MetadataLookupResult {
                status: LookupStatus::ProtectedVersion,
                query_used: query.api_query.clone(),
                storefront: None,
                metadata: None,
                candidates: Vec::new(),
                detected_keyword: Some(kw.to_string()),
                reason: Some(format!("Version protégée (« {kw} ») — à vérifier.")),
            };
            return Ok(CascadeTier1Outcome::Escalate(Box::new(
                CascadePendingEscalation {
                    query,
                    existing,
                    lookup,
                    raw_candidates: Vec::new(),
                    found_sources: Vec::new(),
                },
            )));
        }

        // 2. Garde-fou cohésion d'album live local (ex. 13 pistes de The Chromatica Ball)
        if query
            .local_album_cohesion
            .as_ref()
            .is_some_and(|ctx| ctx.is_live_album)
        {
            let lookup = MetadataLookupResult {
                status: LookupStatus::ProtectedVersion,
                query_used: query.api_query.clone(),
                storefront: None,
                metadata: None,
                candidates: Vec::new(),
                detected_keyword: Some("live".to_string()),
                reason: Some(
                    "Album live local protégé contre l'éclatement studio — à vérifier."
                        .to_string(),
                ),
            };
            return Ok(CascadeTier1Outcome::Resolved(Box::new(lookup)));
        }

        if query.api_query.trim().is_empty() {
            return Ok(CascadeTier1Outcome::Resolved(Box::new(MetadataLookupResult {
                status: LookupStatus::NotFound,
                query_used: String::new(),
                storefront: None,
                metadata: None,
                candidates: Vec::new(),
                detected_keyword: None,
                reason: Some(
                    "Impossible d'extraire un titre exploitable depuis le fichier.".to_string(),
                ),
            })));
        }

        let mut collected: Vec<TrackCandidate> = Vec::new();
        let mut found_sources: Vec<String> = Vec::new();
        let mut transient_errors: Vec<String> = Vec::new();
        let mut any_provider_succeeded = false;

        for (idx, provider) in self.tier1.iter().enumerate() {
            match provider.search(&query).await {
                Ok(cands) => {
                    any_provider_succeeded = true;
                    if !cands.is_empty() {
                        found_sources.push(provider.name().to_string());
                        collected.extend(cands);
                    }

                    // Court-circuit uniquement si Deezer (#1) retourne déjà un Album studio riche
                    // et sans ambiguïté (track_number + pochette HD + genre + score >= 0.88).
                    if idx == 0 && provider.source() == SearchSource::Deezer && !collected.is_empty()
                    {
                        let preview =
                            arbitrate_candidates(&query, collected.clone(), MAX_PIPELINE_CANDIDATES);
                        if let Some(best) = preview.auto_match.as_ref()
                            && Self::is_rich_deezer_album_match(best)
                        {
                            let merged = merge_metadata_non_destructively(
                                &existing,
                                &candidate_to_track_metadata(best),
                            );
                            return Ok(CascadeTier1Outcome::Resolved(Box::new(MetadataLookupResult {
                                status: LookupStatus::Matched,
                                query_used: query.api_query,
                                storefront: Some(best.storefront.clone()),
                                metadata: Some(merged),
                                candidates: Vec::new(),
                                reason: None,
                                detected_keyword: None,
                            })));
                        }
                    }
                }
                Err(ProviderError::Transient(msg)) => {
                    transient_errors.push(msg);
                }
                Err(ProviderError::Unavailable(_)) => {}
            }
        }

        if !any_provider_succeeded
            && let Some(first_err) = transient_errors.into_iter().next()
        {
            return Err(first_err);
        }

        let arbitration = arbitrate_candidates(&query, collected.clone(), MAX_PIPELINE_CANDIDATES);

        if let Some(best) = arbitration.auto_match {
            let merged =
                merge_metadata_non_destructively(&existing, &candidate_to_track_metadata(&best));
            return Ok(CascadeTier1Outcome::Resolved(Box::new(MetadataLookupResult {
                status: LookupStatus::Matched,
                query_used: query.api_query,
                storefront: Some(best.storefront),
                metadata: Some(merged),
                candidates: Vec::new(),
                reason: None,
                detected_keyword: None,
            })));
        }

        let top_score = arbitration
            .ranked_candidates
            .first()
            .map(|c| c.confidence_score)
            .unwrap_or(0.0);

        let reason = if !arbitration.ranked_candidates.is_empty() {
            Some("Suggestions disponibles".to_string())
        } else {
            Some("À réviser".to_string())
        };

        let lookup = MetadataLookupResult {
            status: LookupStatus::NotFound,
            query_used: query.api_query.clone(),
            storefront: None,
            metadata: None,
            candidates: arbitration.ranked_candidates,
            reason,
            detected_keyword: None,
        };

        // Si Tier 1 atteint déjà le seuil de confiance avec des suggestions pertinentes, ne pas solliciter Tier 2.
        if !lookup.candidates.is_empty() && top_score >= TIER1_CONFIDENCE_THRESHOLD {
            return Ok(CascadeTier1Outcome::Resolved(Box::new(lookup)));
        }

        // Bascule automatique vers Tier 2 (MusicBrainz / Discogs) puis Tier 3 (YouTube / SoundCloud)
        Ok(CascadeTier1Outcome::Escalate(Box::new(
            CascadePendingEscalation {
                query,
                existing,
                lookup,
                raw_candidates: collected,
                found_sources,
            },
        )))
    }

    /// Exécute la passe **Tier 2 (OST / Physique)** puis **Tier 3 (Dernier recours filtré)**.
    pub async fn run_tier2_and_tier3(
        &self,
        pending: CascadePendingEscalation,
    ) -> MetadataLookupResult {
        let CascadePendingEscalation {
            query,
            existing,
            mut lookup,
            mut raw_candidates,
            mut found_sources,
        } = pending;

        // Cas 1 : Version protégée -> Tier 3 filtré (±15 s + mots-clés communs)
        if lookup.status == LookupStatus::ProtectedVersion {
            let kw = lookup
                .detected_keyword
                .as_deref()
                .unwrap_or("protégé")
                .to_string();
            let (tier3_cands, all_unavailable) = self.run_tier3(&query, true).await;
            let arb = arbitrate_candidates(&query, tier3_cands, MAX_PIPELINE_CANDIDATES);
            lookup.candidates = arb.ranked_candidates;
            lookup.reason = if !lookup.candidates.is_empty() {
                Some(format!("Version protégée (« {kw} ») · Suggestions disponibles"))
            } else if all_unavailable {
                Some(format!("Version protégée (« {kw} ») · À réviser (yt-dlp absent)"))
            } else {
                Some(format!("Version protégée (« {kw} ») · À réviser"))
            };
            return lookup;
        }

        // Cas 2 : Tier 2 (MusicBrainz puis Discogs) pour OST Nintendo/PSP et CD physiques
        for provider in &self.tier2 {
            if let Ok(cands) = provider.search(&query).await
                && !cands.is_empty()
            {
                found_sources.push(provider.name().to_string());
                raw_candidates.extend(cands);

                let arb = arbitrate_candidates(&query, raw_candidates.clone(), MAX_PIPELINE_CANDIDATES);
                if let Some(best) = arb.auto_match {
                    let merged = merge_metadata_non_destructively(
                        &existing,
                        &candidate_to_track_metadata(&best),
                    );
                    return MetadataLookupResult {
                        status: LookupStatus::Matched,
                        query_used: query.api_query,
                        storefront: Some(best.storefront),
                        metadata: Some(merged),
                        candidates: Vec::new(),
                        reason: None,
                        detected_keyword: None,
                    };
                }

                let top_score = arb
                    .ranked_candidates
                    .first()
                    .map(|c| c.confidence_score)
                    .unwrap_or(0.0);
                lookup.candidates = arb.ranked_candidates;
                if !lookup.candidates.is_empty() {
                    lookup.reason = Some("Suggestions disponibles".to_string());
                }
                if top_score >= TIER1_CONFIDENCE_THRESHOLD {
                    return lookup;
                }
            }
        }

        // Cas 3 : Tier 3 (Dernier recours YouTube, puis SoundCloud uniquement si YouTube est vide)
        let current_top_score = lookup
            .candidates
            .first()
            .map(|c| c.confidence_score)
            .unwrap_or(0.0);

        if lookup.candidates.is_empty() || current_top_score < TIER2_RELIABLE_THRESHOLD {
            let (tier3_cands, _) = self.run_tier3(&query, false).await;
            if !tier3_cands.is_empty() {
                raw_candidates.extend(tier3_cands);
                let arb = arbitrate_candidates(&query, raw_candidates, MAX_PIPELINE_CANDIDATES);
                lookup.candidates = arb.ranked_candidates;
            }
        }

        lookup.reason = if !lookup.candidates.is_empty() {
            Some("Suggestions disponibles".to_string())
        } else {
            Some("À réviser".to_string())
        };

        let _ = found_sources;
        lookup
    }

    async fn run_tier3(
        &self,
        query: &NormalizedQuery,
        allow_soundcloud_alongside_youtube: bool,
    ) -> (Vec<TrackCandidate>, bool) {
        let mut valid_cands: Vec<TrackCandidate> = Vec::new();
        let mut unavailable_count = 0usize;

        for provider in &self.tier3 {
            // SoundCloud uniquement en dernier recours si YouTube n'a rien trouvé (sauf versions protégées)
            if provider.source() == SearchSource::Soundcloud
                && !allow_soundcloud_alongside_youtube
                && !valid_cands.is_empty()
            {
                continue;
            }

            match provider.search(query).await {
                Ok(cands) => {
                    // Double garde-fou strict ±15 s + mots-clés communs (y compris sur providers mockés)
                    let filtered = filter_tier3_candidates(query, cands);
                    valid_cands.extend(filtered);
                }
                Err(ProviderError::Unavailable(_)) => {
                    unavailable_count += 1;
                }
                Err(ProviderError::Transient(_)) => {}
            }
        }

        let all_unavailable = !self.tier3.is_empty() && unavailable_count == self.tier3.len();
        (valid_cands, all_unavailable)
    }

    /// Résolution complète (Tier 1 -> Tier 2 -> Tier 3) pratique pour un appel unitaire.
    pub async fn resolve_full(
        &self,
        query: NormalizedQuery,
        existing: ExistingTrackTags,
    ) -> Result<MetadataLookupResult, String> {
        match self.run_tier1(query, existing).await? {
            CascadeTier1Outcome::Resolved(res) => Ok(*res),
            CascadeTier1Outcome::Escalate(pending) => {
                Ok(self.run_tier2_and_tier3(*pending).await)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identification::normalizer::build_normalized_query;
    use std::path::Path;
    use std::sync::{Arc, Mutex};

    struct MockProvider {
        source: SearchSource,
        name: &'static str,
        tier: ProviderTier,
        response: Result<Vec<TrackCandidate>, ProviderError>,
        call_log: Arc<Mutex<Vec<&'static str>>>,
    }

    impl MetadataProvider for MockProvider {
        fn source(&self) -> SearchSource {
            self.source.clone()
        }
        fn name(&self) -> &'static str {
            self.name
        }
        fn tier(&self) -> ProviderTier {
            self.tier
        }
        fn search<'a>(
            &'a self,
            _query: &'a NormalizedQuery,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<TrackCandidate>, ProviderError>> + Send + 'a>>
        {
            let log = Arc::clone(&self.call_log);
            let name = self.name;
            let resp = self.response.clone();
            Box::pin(async move {
                log.lock().unwrap().push(name);
                resp
            })
        }
    }

    fn sample_cand(
        source: MetadataSource,
        artist: &str,
        title: &str,
        album: &str,
        duration_secs: Option<u64>,
        release_type: ReleaseType,
    ) -> TrackCandidate {
        let platform = match source {
            MetadataSource::Deezer => "Deezer",
            MetadataSource::AppleMusic => "Apple Music",
            MetadataSource::MusicBrainz => "MusicBrainz",
            MetadataSource::Discogs => "Discogs",
            MetadataSource::YtDlp => "YouTube",
            MetadataSource::Genius => "Genius",
            MetadataSource::Manual => "Manual",
        };
        TrackCandidate {
            title: title.to_string(),
            artist: artist.to_string(),
            album_artist: artist.to_string(),
            album: album.to_string(),
            track_number: Some(4),
            track_total: Some(12),
            disc_number: Some(1),
            disc_total: Some(1),
            year: Some(2024),
            genre: Some("Pop".to_string()),
            artwork_url: Some("https://cdn.example.com/1000x1000.jpg".to_string()),
            is_compilation: release_type == ReleaseType::Compilation,
            storefront: platform.to_string(),
            confidence_score: 0.90,
            source: Some(source),
            platform: Some(platform.to_string()),
            duration_secs,
            bpm: Some(118),
            release_type: Some(release_type),
            album_id: None,
        }
    }

    #[tokio::test]
    async fn queries_deezer_first_then_apple_music_and_prefers_album_over_single() {
        let log = Arc::new(Mutex::new(Vec::new()));

        // Deezer #1 ne trouve que le Single -> la cascade interroge Apple Music #2 qui a l'Album studio !
        let deezer_single = sample_cand(
            MetadataSource::Deezer,
            "Bad Gyal",
            "Chulo pt.2 (feat. Tokischa & Young Miko)",
            "Chulo pt.2 - Single",
            Some(219),
            ReleaseType::Single,
        );
        let apple_album = sample_cand(
            MetadataSource::AppleMusic,
            "Bad Gyal",
            "Chulo pt.2 (feat. Tokischa & Young Miko)",
            "La Joia",
            Some(220),
            ReleaseType::Album,
        );

        let pipeline = CascadePipeline {
            tier1: vec![
                Box::new(MockProvider {
                    source: SearchSource::Deezer,
                    name: "Deezer",
                    tier: ProviderTier::Tier1Commercial,
                    response: Ok(vec![deezer_single]),
                    call_log: Arc::clone(&log),
                }),
                Box::new(MockProvider {
                    source: SearchSource::AppleMusic,
                    name: "Apple Music",
                    tier: ProviderTier::Tier1Commercial,
                    response: Ok(vec![apple_album]),
                    call_log: Arc::clone(&log),
                }),
            ],
            tier2: vec![],
            tier3: vec![],
        };

        let existing = ExistingTrackTags {
            duration_secs: Some(219),
            ..Default::default()
        };
        let query = build_normalized_query(
            Path::new("/Downloads/Bad Gyal - Chulo pt.2.mp3"),
            &existing,
            None,
        );

        let result = pipeline.resolve_full(query, existing).await.unwrap();
        assert_eq!(*log.lock().unwrap(), vec!["Deezer", "Apple Music"]);
        assert_eq!(result.status, LookupStatus::Matched);
        let meta = result.metadata.unwrap();
        assert_eq!(meta.album, "La Joia");
        assert_eq!(meta.album_artist, "Bad Gyal");
    }

    #[tokio::test]
    async fn escalates_automatically_to_tier2_musicbrainz_for_nintendo_ost_when_tier1_returns_noise()
    {
        let log = Arc::new(Mutex::new(Vec::new()));

        let off_topic_tier1 = sample_cand(
            MetadataSource::Deezer,
            "Koji Kondo",
            "Majora's Mask",
            "Zelda OST",
            Some(220),
            ReleaseType::Soundtrack,
        );
        let mb_ost = sample_cand(
            MetadataSource::MusicBrainz,
            "Koji Kondo",
            "Cave Dungeon",
            "Super Mario 64 Original Soundtrack",
            Some(225),
            ReleaseType::Soundtrack,
        );

        let pipeline = CascadePipeline {
            tier1: vec![
                Box::new(MockProvider {
                    source: SearchSource::Deezer,
                    name: "Deezer",
                    tier: ProviderTier::Tier1Commercial,
                    response: Ok(vec![off_topic_tier1]),
                    call_log: Arc::clone(&log),
                }),
                Box::new(MockProvider {
                    source: SearchSource::AppleMusic,
                    name: "Apple Music",
                    tier: ProviderTier::Tier1Commercial,
                    response: Ok(vec![]),
                    call_log: Arc::clone(&log),
                }),
            ],
            tier2: vec![Box::new(MockProvider {
                source: SearchSource::MusicBrainz,
                name: "MusicBrainz",
                tier: ProviderTier::Tier2PhysicalOst,
                response: Ok(vec![mb_ost]),
                call_log: Arc::clone(&log),
            })],
            tier3: vec![Box::new(MockProvider {
                source: SearchSource::Youtube,
                name: "YouTube",
                tier: ProviderTier::Tier3Fallback,
                response: Ok(vec![]),
                call_log: Arc::clone(&log),
            })],
        };

        let existing = ExistingTrackTags {
            title: Some("Cave Dungeon".into()),
            album: Some("Super Mario 64".into()),
            duration_secs: Some(225),
            ..Default::default()
        };
        let query = build_normalized_query(
            Path::new("/Music/Super Mario 64/1-45. Cave Dungeon.mp3"),
            &existing,
            None,
        );

        let result = pipeline.resolve_full(query, existing).await.unwrap();
        assert_eq!(*log.lock().unwrap(), vec!["Deezer", "Apple Music", "MusicBrainz"]);
        assert_eq!(result.status, LookupStatus::Matched);
        let meta = result.metadata.unwrap();
        assert_eq!(meta.title, "Cave Dungeon");
        assert_eq!(meta.album, "Super Mario 64 Original Soundtrack");
        assert_eq!(meta.source, Some(MetadataSource::MusicBrainz));
    }

    #[tokio::test]
    async fn triggers_tier3_youtube_with_strict_duration_filter_and_skips_soundcloud_when_youtube_matches()
    {
        let log = Arc::new(Mutex::new(Vec::new()));

        let yt_bad_48min = sample_cand(
            MetadataSource::YtDlp,
            "OST Channel",
            "Pause Menu Full OST",
            "YouTube",
            Some(48 * 60 + 56),
            ReleaseType::Unknown,
        );
        let yt_good = sample_cand(
            MetadataSource::YtDlp,
            "Nintendo",
            "Pause Menu",
            "OST",
            Some(36),
            ReleaseType::Unknown,
        );

        let pipeline = CascadePipeline {
            tier1: vec![Box::new(MockProvider {
                source: SearchSource::Deezer,
                name: "Deezer",
                tier: ProviderTier::Tier1Commercial,
                response: Ok(vec![]),
                call_log: Arc::clone(&log),
            })],
            tier2: vec![Box::new(MockProvider {
                source: SearchSource::MusicBrainz,
                name: "MusicBrainz",
                tier: ProviderTier::Tier2PhysicalOst,
                response: Ok(vec![]),
                call_log: Arc::clone(&log),
            })],
            tier3: vec![
                Box::new(MockProvider {
                    source: SearchSource::Youtube,
                    name: "YouTube",
                    tier: ProviderTier::Tier3Fallback,
                    response: Ok(vec![yt_bad_48min, yt_good]),
                    call_log: Arc::clone(&log),
                }),
                Box::new(MockProvider {
                    source: SearchSource::Soundcloud,
                    name: "SoundCloud",
                    tier: ProviderTier::Tier3Fallback,
                    response: Ok(vec![]),
                    call_log: Arc::clone(&log),
                }),
            ],
        };

        let existing = ExistingTrackTags {
            title: Some("Pause Menu".into()),
            duration_secs: Some(35),
            ..Default::default()
        };
        let query = build_normalized_query(Path::new("/Downloads/008 - Pause Menu.mp3"), &existing, None);

        let result = pipeline.resolve_full(query, existing).await.unwrap();
        assert_eq!(*log.lock().unwrap(), vec!["Deezer", "MusicBrainz", "YouTube"]);
        assert_eq!(result.status, LookupStatus::NotFound);
        assert_eq!(result.candidates.len(), 1);
        assert_eq!(result.candidates[0].title, "Pause Menu");
        assert_eq!(result.candidates[0].duration_secs, Some(36));
    }
}
