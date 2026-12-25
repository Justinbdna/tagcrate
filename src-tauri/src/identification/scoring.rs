//! Module 3 : Moteur d'arbitrage et de scoring déterministe pur — Issue #85.
//!
//! Caractéristiques clés :
//! - Scoring multi-critères : similarité normalisée du titre (fuzzy `strsim` + tokens),
//!   proximité de durée, correspondance artiste, type de sortie (`Album` vs `Single`).
//! - Seuil de rejet dur : élimine tout candidat hors-sujet ou avec écart de durée > ±15 s.
//! - Priorité `Album` > `Single` à artiste identique et durée cohérente (±3 s),
//!   exposition explicite `ReleaseType`, et **aucune déduplication croisée** entre `Single` et `Album`.
//! - Malus forts sur compilations (`by DJ ...`, `Various Artists` hors OST), DJ Mixes (`[Mixed]`, `DJ Mix`)
//!   et reprises / uploaders tiers (`The Greatest Bits`, `Mario Torres`, etc.).
//! - Intégrité des numéros de partie (`Part I` ≠ `Pt. 2`) et garde-fou durée + cohésion
//!   d'album/dossier local pour éviter l'éclatement d'albums live (ex. *The Chromatica Ball*).

use std::collections::HashMap;

use strsim::{jaro_winkler, normalized_levenshtein};

use crate::identification::normalizer::{
    LocalAlbumContext, NormalizedQuery, extract_part_number, looks_like_live_album_or_folder,
    normalize_for_match_unicode,
};
use crate::models::{MetadataSource, ReleaseType, TrackCandidate};
use crate::tagger::rules::{
    canonical_protected_keyword, detect_all_protected_keywords, detect_protected_keyword,
    extract_primary_artist, is_compilation_artist_value, looks_like_artist_retrospective_album,
    looks_like_multi_artist_compilation_album, strip_feat_from_title,
};

/// Écart maximal de durée (en secondes) toléré avant rejet dur.
pub const MAX_DURATION_DELTA_SECS: u64 = 15;

/// Écart de durée maximal (en secondes) pour appliquer la priorité `Album` > `Single`.
pub const ALBUM_OVER_SINGLE_DURATION_TOLERANCE_SECS: u64 = 3;

/// Seuil minimal de similarité de titre pour éviter les faux positifs hors-sujet.
pub const MIN_TITLE_SIMILARITY: f32 = 0.50;

/// Seuil dur final en-dessous duquel un candidat est intégralement rejeté (jamais affiché).
pub const HARD_REJECT_SCORE: f32 = 0.52;

/// Seuil de confiance requis pour une correspondance automatique (`LookupStatus::Matched`).
pub const AUTO_MATCH_THRESHOLD: f32 = 0.82;

/// Seuil de confiance Tier 1 en-dessous duquel on bascule automatiquement sur Tier 2 (MusicBrainz/Discogs).
pub const TIER1_CONFIDENCE_THRESHOLD: f32 = 0.78;

/// Seuil minimal de fiabilité Tier 1+2 avant de déclencher le dernier recours Tier 3 (`yt-dlp`).
pub const TIER2_RELIABLE_THRESHOLD: f32 = 0.62;

const STOPWORDS: &[&str] = &[
    "the", "a", "an", "of", "in", "on", "at", "to", "for", "and", "or", "by", "from", "with",
    "le", "la", "les", "du", "de", "des", "et", "en", "un", "une", "el", "los", "las", "del", "y",
    "official", "video", "audio", "music", "hd", "hq",
];

const DJ_MIX_MARKERS: &[&str] = &[
    "[mixed]",
    "(mixed)",
    "dj mix",
    "continuous mix",
    "non-stop mix",
    "nonstop mix",
    "megamix",
    "afrostyle mix",
    "party mix",
    "club mix compilation",
];

const THIRD_PARTY_COVER_MARKERS: &[&str] = &[
    "karaoke",
    "tribute",
    "made famous by",
    "originally performed by",
    "in the style of",
    "cover version",
    "piano cover",
    "guitar cover",
    "lullaby version",
    "music box",
    "backing track",
    "soundalike",
    "ringtone",
    "8-bit",
    "8 bit",
    "chiptune",
    "video game covers",
    "retro covers",
];

const KNOWN_COVER_UPLOADERS: &[&str] = &[
    "the greatest bits",
    "vitamin string quartet",
    "kidz bop",
    "kidz bop kids",
    "piano dreamers",
    "8-bit arcade",
    "8 bit arcade",
    "arcade player",
    "twinkle twinkle little rock star",
    "rockabye baby",
    "prosound karaoke",
    "sing king",
    "karaoke version",
    "ameritz",
    "hit crew",
];

const OST_MARKERS: &[&str] = &[
    "soundtrack",
    "original soundtrack",
    "original game soundtrack",
    "original motion picture",
    "ost",
    "bande originale",
    "nintendo",
    "super mario",
    "mario 64",
    "zelda",
    "pokemon",
    "dsi",
    "wii",
    "gamecube",
    "psp",
    "playstation",
    "video game",
];

/// Motif structuré d'un rejet dur dans le moteur d'arbitrage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RejectionReason {
    TitleMismatch,
    ArtistMismatch,
    DurationMismatch {
        local: u64,
        candidate: u64,
        delta: u64,
    },
    PartNumberMismatch {
        local_part: u8,
        candidate_part: u8,
    },
    LiveAlbumCohesionGuard,
    CoverOrKaraokeRejected,
    ScoreBelowThreshold,
}

/// Détail transparent du score calculé pour un candidat.
#[derive(Debug, Clone, PartialEq)]
pub struct ScoreBreakdown {
    pub title_similarity: f32,
    pub artist_similarity: f32,
    pub duration_adjustment: f32,
    pub release_adjustment: f32,
    pub penalty_total: f32,
    pub final_score: f32,
}

/// Résultat complet d'évaluation d'un candidat par le moteur pur.
#[derive(Debug, Clone)]
pub struct CandidateEvaluation {
    pub candidate: TrackCandidate,
    pub release_type: ReleaseType,
    pub accepted: bool,
    pub auto_match_eligible: bool,
    pub rejection_reason: Option<RejectionReason>,
    pub breakdown: ScoreBreakdown,
}

/// Résultat global de l'arbitrage sur un ensemble de candidats.
#[derive(Debug, Clone)]
pub struct ArbitrationResult {
    pub auto_match: Option<TrackCandidate>,
    pub ranked_candidates: Vec<TrackCandidate>,
    pub rejected_count: usize,
    pub blocked_by_live_guard: bool,
}

fn significant_tokens(normalized: &str) -> Vec<&str> {
    let all: Vec<&str> = normalized.split_whitespace().collect();
    let filtered: Vec<&str> = all
        .iter()
        .copied()
        .filter(|tok| !STOPWORDS.contains(tok))
        .collect();
    if filtered.is_empty() { all } else { filtered }
}

/// Calcule la similarité normalisée (0.0..=1.0) combinant matching exact/flou par tokens
/// et distance de Levenshtein / Jaro-Winkler via `strsim`.
pub fn fuzzy_token_similarity(expected: &str, candidate: &str) -> f32 {
    let exp = normalize_for_match_unicode(expected);
    let cand = normalize_for_match_unicode(candidate);
    if exp.is_empty() || cand.is_empty() {
        return 0.0;
    }
    if exp == cand {
        return 1.0;
    }

    let exp_tokens = significant_tokens(&exp);
    let cand_tokens = significant_tokens(&cand);
    if exp_tokens.is_empty() || cand_tokens.is_empty() {
        return 0.0;
    }

    // Correspondance token par token (exacte ou Levenshtein normalisé >= 0.80 pour gérer une faute légère)
    let mut matched_weight = 0.0f32;
    let mut hard_matches = 0usize;
    for &et in &exp_tokens {
        let mut best_tok = 0.0f32;
        for &ct in &cand_tokens {
            if et == ct {
                best_tok = 1.0;
                break;
            }
            if et.len() >= 4 && ct.len() >= 4 {
                let lev = normalized_levenshtein(et, ct) as f32;
                if lev >= 0.80 {
                    best_tok = best_tok.max(lev);
                }
            }
        }
        if best_tok >= 0.80 {
            hard_matches += 1;
            matched_weight += best_tok;
        }
    }

    // Garde-fou anti-faux-positifs : si AUCUN token ne correspond (ni exactement ni à >=0.80),
    // on n'autorise qu'une similarité directe de chaîne très élevée (ex. mot collé "part2" vs "part 2")
    let compact_exp: String = exp.chars().filter(|c| !c.is_whitespace()).collect();
    let compact_cand: String = cand.chars().filter(|c| !c.is_whitespace()).collect();
    let compact_lev = normalized_levenshtein(&compact_exp, &compact_cand) as f32;

    if hard_matches == 0 {
        if compact_lev >= 0.84 {
            return compact_lev * 0.92;
        }
        return (compact_lev * 0.35).min(0.30);
    }

    let recall = matched_weight / exp_tokens.len().max(1) as f32;
    let dice = (2.0 * matched_weight) / (exp_tokens.len() + cand_tokens.len()).max(1) as f32;
    let lev = normalized_levenshtein(&exp, &cand) as f32;
    let jw = jaro_winkler(&exp, &cand) as f32;

    // Bonus sous-séquence contiguë (ex. titre court dans un titre légèrement sous-titré)
    let contiguous = cand_tokens
        .windows(exp_tokens.len())
        .any(|w| w == exp_tokens.as_slice());

    let base = recall * 0.50 + dice * 0.25 + lev * 0.15 + jw * 0.10;
    let boosted = if contiguous && (exp_tokens.len() >= 2 || cand_tokens.len() <= 2) {
        base.max(0.88)
    } else {
        base
    };

    boosted.clamp(0.0, 1.0)
}

/// Vérifie si la requête ou le candidat relève d'une bande originale (OST / jeu vidéo / film).
pub fn is_ost_context(query: &NormalizedQuery, candidate: &TrackCandidate) -> bool {
    let mut fields = vec![
        query.clean_title.as_str(),
        query.full_title_hint.as_str(),
        candidate.album.as_str(),
        candidate.title.as_str(),
    ];
    if let Some(a) = query.album_hint.as_deref() {
        fields.push(a);
    }
    if let Some(art) = query.primary_artist.as_deref() {
        fields.push(art);
    }
    if let Some(g) = candidate.genre.as_deref() {
        fields.push(g);
    }
    if candidate.release_type == Some(ReleaseType::Soundtrack) {
        return true;
    }

    fields.into_iter().any(|field| {
        let lower = field.to_ascii_lowercase();
        let norm = normalize_for_match_unicode(field);
        OST_MARKERS
            .iter()
            .any(|m| lower.contains(m) || norm.contains(m))
    })
}

/// Détecte un DJ Mix ou une compilation mixée (`[Mixed]`, `DJ Mix`, `AFROSTYLE MIX`, etc.).
pub fn is_dj_mix_candidate(candidate: &TrackCandidate) -> bool {
    let title_lower = candidate.title.to_ascii_lowercase();
    let album_lower = candidate.album.to_ascii_lowercase();
    let artist_lower = candidate.artist.to_ascii_lowercase();
    let album_artist_lower = candidate.album_artist.to_ascii_lowercase();

    for marker in DJ_MIX_MARKERS {
        if title_lower.contains(marker) || album_lower.contains(marker) {
            return true;
        }
    }

    if album_lower.contains(" by dj ")
        || album_lower.starts_with("dj ")
        || album_artist_lower.starts_with("dj ")
        || (album_lower.contains(" mix") && !album_lower.contains("remix"))
    {
        // Évite de pénaliser un véritable artiste dont le nom commence par DJ (ex. DJ Snake)
        let primary_norm = normalize_for_match_unicode(&extract_primary_artist(&candidate.artist));
        let alb_artist_norm = normalize_for_match_unicode(&candidate.album_artist);
        if album_lower.contains(" by dj ")
            || title_lower.contains("[mixed]")
            || title_lower.contains("(mixed)")
            || (album_artist_lower.starts_with("dj ") && alb_artist_norm != primary_norm)
            || (album_lower.contains(" mix")
                && !artist_lower.contains("mix")
                && (album_lower.contains("style")
                    || album_lower.contains("party")
                    || album_lower.contains("dj")
                    || album_lower.contains("club")))
        {
            return true;
        }
    }

    false
}

/// Détecte une compilation multi-artistes ou de DJ (`by DJ ...`, `Various Artists` hors OST).
pub fn is_penalized_compilation(candidate: &TrackCandidate, is_ost: bool) -> bool {
    let album_lower = candidate.album.to_ascii_lowercase();
    let primary = extract_primary_artist(&candidate.artist);

    if album_lower.contains(" by dj ") || album_lower.contains("presents:") {
        return true;
    }

    if is_ost {
        return false;
    }

    candidate.is_compilation
        || candidate.release_type == Some(ReleaseType::Compilation)
        || is_compilation_artist_value(&candidate.album_artist)
        || looks_like_multi_artist_compilation_album(&candidate.album, &primary)
}

/// Détecte une reprise, un karaoke, un tribute ou un uploader tiers notoire (`The Greatest Bits`, etc.).
pub fn is_third_party_cover_or_tribute(candidate: &TrackCandidate, query: &NormalizedQuery) -> bool {
    let query_lower = format!("{} {}", query.clean_title, query.full_title_hint).to_ascii_lowercase();
    let title_lower = candidate.title.to_ascii_lowercase();
    let album_lower = candidate.album.to_ascii_lowercase();
    let artist_norm = normalize_for_match_unicode(&candidate.artist);
    let album_artist_norm = normalize_for_match_unicode(&candidate.album_artist);

    if KNOWN_COVER_UPLOADERS
        .iter()
        .any(|u| artist_norm.contains(u) || album_artist_norm.contains(u))
    {
        return true;
    }

    if THIRD_PARTY_COVER_MARKERS.iter().any(|marker| {
        !query_lower.contains(marker)
            && (title_lower.contains(marker)
                || album_lower.contains(marker)
                || artist_norm.contains(marker))
    }) {
        return true;
    }

    if !query_lower.contains("cover")
        && (title_lower.contains("(cover)")
            || title_lower.contains("[cover]")
            || album_lower.contains("covers"))
    {
        return true;
    }

    false
}

/// Détermine explicitement le `ReleaseType` (`Album`, `Single`, `Ep`, `Compilation`, `Soundtrack`, `Live`).
pub fn classify_release_type(candidate: &TrackCandidate, is_ost: bool) -> ReleaseType {
    if looks_like_live_album_or_folder(&candidate.album)
        || detect_protected_keyword(&candidate.title) == Some("live")
    {
        return ReleaseType::Live;
    }

    if is_ost
        && (candidate.release_type == Some(ReleaseType::Soundtrack)
            || candidate.album.to_ascii_lowercase().contains("soundtrack")
            || candidate.album.to_ascii_lowercase().contains("ost")
            || candidate
                .genre
                .as_deref()
                .is_some_and(|g| g.eq_ignore_ascii_case("soundtrack")))
    {
        return ReleaseType::Soundtrack;
    }

    if is_dj_mix_candidate(candidate) || is_penalized_compilation(candidate, is_ost) {
        return ReleaseType::Compilation;
    }

    let album_lower = candidate.album.to_ascii_lowercase();
    if album_lower.ends_with(" - single") || album_lower.ends_with("(single)") {
        return ReleaseType::Single;
    }
    if album_lower.ends_with(" - ep") || album_lower.ends_with("(ep)") {
        return ReleaseType::Ep;
    }

    if let Some(explicit) = candidate.release_type
        && explicit != ReleaseType::Unknown
    {
        return explicit;
    }

    let norm_album = normalize_for_match_unicode(&candidate.album);
    let norm_title = normalize_for_match_unicode(&strip_feat_from_title(&candidate.title));

    if candidate.track_total == Some(1)
        || (candidate.track_total.is_some_and(|t| t <= 2) && norm_album == norm_title)
    {
        return ReleaseType::Single;
    }

    if candidate.track_total.is_some_and(|t| (3..=6).contains(&t))
        && album_lower.contains("ep")
    {
        return ReleaseType::Ep;
    }

    if !norm_album.is_empty() && norm_album != norm_title {
        return ReleaseType::Album;
    }

    if candidate.track_total.is_some_and(|t| t >= 4) {
        return ReleaseType::Album;
    }

    ReleaseType::Single
}

/// Vérifie si le garde-fou cohésion live bloque un candidat studio pour une piste issue
/// d'un album/concert live local (ex. 13 pistes de *The Chromatica Ball*).
pub fn violates_live_album_cohesion(
    query: &NormalizedQuery,
    candidate: &TrackCandidate,
    release_type: ReleaseType,
) -> bool {
    let Some(cohesion) = query.local_album_cohesion.as_ref() else {
        return false;
    };
    if !cohesion.is_live_album {
        return false;
    }
    if release_type == ReleaseType::Live {
        return false;
    }

    // Si le candidat appartient au même album live local, on ne le bloque pas
    if let Some(local_alb) = cohesion.album_name.as_deref()
        && fuzzy_token_similarity(local_alb, &candidate.album) >= 0.75
    {
        return false;
    }

    // Un album live local cohésif ne doit jamais être éclaté vers des albums studio / singles studio
    true
}

/// Évalue de façon déterministe un candidat par rapport à la requête normalisée.
pub fn evaluate_candidate(
    query: &NormalizedQuery,
    raw_candidate: &TrackCandidate,
) -> CandidateEvaluation {
    let is_ost = is_ost_context(query, raw_candidate);
    let release_type = classify_release_type(raw_candidate, is_ost);
    let mut candidate = raw_candidate.clone();
    candidate.release_type = Some(release_type);

    let reject = |reason: RejectionReason,
                  title_sim: f32,
                  artist_sim: f32,
                  dur_adj: f32,
                  rel_adj: f32,
                  pen: f32| {
        CandidateEvaluation {
            candidate: candidate.clone(),
            release_type,
            accepted: false,
            auto_match_eligible: false,
            rejection_reason: Some(reason),
            breakdown: ScoreBreakdown {
                title_similarity: title_sim,
                artist_similarity: artist_sim,
                duration_adjustment: dur_adj,
                release_adjustment: rel_adj,
                penalty_total: pen,
                final_score: 0.0,
            },
        }
    };

    // 1. Garde-fou cohésion album live (ex. 13 pistes de The Chromatica Ball -> jamais éclatées en studio)
    if violates_live_album_cohesion(query, &candidate, release_type) {
        return reject(RejectionReason::LiveAlbumCohesionGuard, 0.0, 0.0, 0.0, 0.0, 1.0);
    }

    // 2. Garde-fou strict de durée (> ±15 s => rejet dur immédiat)
    let mut duration_adjustment = 0.0f32;
    if let (Some(local_dur), Some(cand_dur)) = (query.duration_secs, candidate.duration_secs) {
        let delta = local_dur.abs_diff(cand_dur);
        if delta > MAX_DURATION_DELTA_SECS {
            return reject(
                RejectionReason::DurationMismatch {
                    local: local_dur,
                    candidate: cand_dur,
                    delta,
                },
                0.0,
                0.0,
                -1.0,
                0.0,
                1.0,
            );
        }
        duration_adjustment = match delta {
            0..=2 => 0.10,
            3 => 0.08,
            4..=6 => 0.04,
            7..=10 => 0.0,
            _ => -0.07,
        };
    }

    // 3. Intégrité stricte des numéros de partie (`Part I` ≠ `Pt. 2`)
    let cand_part = extract_part_number(&candidate.title);
    if let (Some(lp), Some(cp)) = (&query.local_part_number, &cand_part)
        && lp.number != cp.number
    {
        return reject(
            RejectionReason::PartNumberMismatch {
                local_part: lp.number,
                candidate_part: cp.number,
            },
            0.0,
            0.0,
            duration_adjustment,
            0.0,
            1.0,
        );
    }

    // 4. Similarité du titre (fuzzy + tokens)
    let stripped_cand_title = strip_feat_from_title(&candidate.title);
    let title_similarity = fuzzy_token_similarity(&query.clean_title, &stripped_cand_title)
        .max(fuzzy_token_similarity(&query.clean_title, &candidate.title))
        .max(fuzzy_token_similarity(&query.full_title_hint, &candidate.title));

    if title_similarity < MIN_TITLE_SIMILARITY {
        return reject(
            RejectionReason::TitleMismatch,
            title_similarity,
            0.0,
            duration_adjustment,
            0.0,
            0.0,
        );
    }

    // 5. Correspondance artiste (avec tolérance OST si album_hint correspond exactement)
    let album_similarity = query
        .album_hint
        .as_deref()
        .map(|alb| fuzzy_token_similarity(alb, &candidate.album))
        .unwrap_or(0.0);

    let artist_similarity = if let Some(expected_artist) = query.primary_artist.as_deref() {
        let cand_primary = extract_primary_artist(&candidate.artist);
        let mut sim = fuzzy_token_similarity(expected_artist, &candidate.artist)
            .max(fuzzy_token_similarity(expected_artist, &cand_primary));
        if !is_compilation_artist_value(&candidate.album_artist) {
            let alb_art_primary = extract_primary_artist(&candidate.album_artist);
            sim = sim
                .max(fuzzy_token_similarity(expected_artist, &candidate.album_artist))
                .max(fuzzy_token_similarity(expected_artist, &alb_art_primary));
        }

        // Vérifie aussi si l'artiste attendu apparaît en featuring dans le titre candidat
        let cand_title_norm = normalize_for_match_unicode(&candidate.title);
        let exp_artist_norm = normalize_for_match_unicode(expected_artist);
        if !exp_artist_norm.is_empty() && cand_title_norm.contains(&exp_artist_norm) {
            sim = sim.max(0.75);
        }

        if sim < 0.45 && !(is_ost && album_similarity >= 0.72) {
            return reject(
                RejectionReason::ArtistMismatch,
                title_similarity,
                sim,
                duration_adjustment,
                0.0,
                0.0,
            );
        }
        sim
    } else {
        // Sans indice artiste, neutre mais ne permet pas un auto-match trop faible
        0.72
    };

    // 6. Malus forts : compilations, DJ Mixes, reprises / uploaders tiers, versions parasites
    let mut penalty_total = 0.0f32;
    let is_dj_mix = is_dj_mix_candidate(&candidate);
    let is_comp = is_penalized_compilation(&candidate, is_ost);
    let is_cover = is_third_party_cover_or_tribute(&candidate, query);
    let is_retro = looks_like_artist_retrospective_album(&candidate.album);

    if is_cover {
        let lower_t = candidate.title.to_ascii_lowercase();
        let lower_a = candidate.album.to_ascii_lowercase();
        if lower_t.contains("karaoke") || lower_a.contains("karaoke") {
            return reject(
                RejectionReason::CoverOrKaraokeRejected,
                title_similarity,
                artist_similarity,
                duration_adjustment,
                0.0,
                1.0,
            );
        }
        penalty_total += 0.52;
    }

    if is_dj_mix && query.protected_keyword.is_none() {
        penalty_total += 0.42;
    } else if is_comp {
        penalty_total += 0.35;
    } else if is_retro {
        penalty_total += 0.10;
    }

    // Si le titre local a un numéro de partie mais le candidat l'a perdu (ou inversement)
    if query.local_part_number.is_some() != cand_part.is_some() {
        penalty_total += 0.22;
    }

    // Pénalité si le candidat porte un mot-clé protégé (Live/Remix/Demo/Work Tape/…) non demandé localement,
    // ou si un résultat studio standard tente de remplacer une variante protégée locale (#88).
    let cand_protected_all = detect_all_protected_keywords(&candidate.title);
    if !cand_protected_all.is_empty() && query.protected_keyword.is_none() {
        penalty_total += 0.28;
    } else if let Some(expected_kw) = query.protected_keyword {
        let expected_canon = canonical_protected_keyword(expected_kw);
        if cand_protected_all.contains(&expected_canon) {
            duration_adjustment += 0.06;
        } else {
            penalty_total += 0.35;
        }
    }

    // 7. Ajustement selon type de sortie : priorité Album > EP > Single
    //    (jamais de bonus Album sur une reprise / tribute tiers ou un DJ Mix)
    let release_adjustment = if is_cover {
        -0.10
    } else {
        match release_type {
            ReleaseType::Album => 0.08,
            ReleaseType::Soundtrack => 0.08,
            ReleaseType::Ep => 0.03,
            ReleaseType::Single => 0.0,
            ReleaseType::Live => {
                if query.protected_keyword == Some("live") {
                    0.06
                } else {
                    -0.12
                }
            }
            ReleaseType::Compilation => -0.05,
            ReleaseType::Unknown => -0.02,
        }
    };

    // 8. Calcul du score final pondéré (plafond avant bonus de sortie pour préserver l'écart Album > Single)
    let mut raw_score = if query.primary_artist.is_some() {
        title_similarity * 0.56 + artist_similarity * 0.34
    } else {
        title_similarity * 0.84
    };

    if album_similarity >= 0.70 {
        raw_score += 0.06;
    }
    if candidate.artwork_url.is_some() {
        raw_score += 0.015;
    }
    if candidate.track_number.is_some() {
        raw_score += 0.015;
    }

    let base_before_release = (raw_score + duration_adjustment).min(0.91);
    let max_cap = match release_type {
        ReleaseType::Album | ReleaseType::Soundtrack if !is_cover && !is_comp && !is_dj_mix => 0.99,
        ReleaseType::Ep if !is_cover => 0.94,
        ReleaseType::Single => 0.91,
        _ => 0.90,
    };
    let final_score =
        (base_before_release + release_adjustment - penalty_total).clamp(0.0, max_cap);

    if final_score < HARD_REJECT_SCORE {
        return reject(
            RejectionReason::ScoreBelowThreshold,
            title_similarity,
            artist_similarity,
            duration_adjustment,
            release_adjustment,
            penalty_total,
        );
    }

    candidate.confidence_score = final_score;

    let is_tier3 = candidate.source == Some(MetadataSource::YtDlp);
    let distinctive_without_artist = query.primary_artist.is_some()
        || query.album_hint.is_some()
        || (normalize_for_match_unicode(&query.clean_title)
            .chars()
            .filter(|c| !c.is_whitespace())
            .count()
            >= 8
            && title_similarity >= 0.96);

    let auto_match_eligible = !is_tier3
        && query.protected_keyword.is_none()
        && !is_cover
        && !is_dj_mix
        && !is_comp
        && query.local_part_number.is_some() == cand_part.is_some()
        && distinctive_without_artist
        && final_score >= AUTO_MATCH_THRESHOLD;

    CandidateEvaluation {
        candidate,
        release_type,
        accepted: true,
        auto_match_eligible,
        rejection_reason: None,
        breakdown: ScoreBreakdown {
            title_similarity,
            artist_similarity,
            duration_adjustment,
            release_adjustment,
            penalty_total,
            final_score,
        },
    }
}

/// Clé de déduplication respectant strictement la séparation `Album` vs `Single` :
/// un `Single` et un `Album` du même morceau ne sont **JAMAIS** fusionnés ni dédupliqués entre eux.
fn dedup_bucket_key(cand: &TrackCandidate, release_type: ReleaseType) -> (String, String, ReleaseType, String) {
    let artist_key = normalize_for_match_unicode(&extract_primary_artist(&cand.artist));
    let title_key = normalize_for_match_unicode(&strip_feat_from_title(&cand.title));
    let album_key = match release_type {
        ReleaseType::Single => "single".to_string(),
        _ => normalize_for_match_unicode(&cand.album),
    };
    (artist_key, title_key, release_type, album_key)
}

fn candidate_richness(c: &TrackCandidate) -> u8 {
    let mut r = 0u8;
    if c.track_number.is_some() {
        r += 2;
    }
    if c.disc_number.is_some() {
        r += 1;
    }
    if c.artwork_url.is_some() {
        r += 2;
    }
    if c.genre.is_some() {
        r += 1;
    }
    if c.year.is_some() {
        r += 1;
    }
    if c.duration_secs.is_some() {
        r += 1;
    }
    // Légère préférence pour Deezer (#1) à richesse égale
    if c.source == Some(MetadataSource::Deezer) {
        r += 1;
    }
    r
}

/// Arbitre, filtre, déduplique (sans jamais fusionner `Album` et `Single`) et classe
/// les candidats selon toutes les règles de l'Issue #85.
pub fn arbitrate_candidates(
    query: &NormalizedQuery,
    raw_candidates: Vec<TrackCandidate>,
    max_results: usize,
) -> ArbitrationResult {
    let mut accepted: Vec<CandidateEvaluation> = Vec::new();
    let mut rejected_count = 0usize;
    let mut blocked_by_live_guard = false;

    for cand in raw_candidates {
        let eval = evaluate_candidate(query, &cand);
        if eval.accepted {
            accepted.push(eval);
        } else {
            rejected_count += 1;
            if eval.rejection_reason == Some(RejectionReason::LiveAlbumCohesionGuard) {
                blocked_by_live_guard = true;
            }
        }
    }

    // Déduplication intra-catégorie : JAMAIS entre Album et Single
    let mut deduped: HashMap<(String, String, ReleaseType, String), CandidateEvaluation> =
        HashMap::new();
    for eval in accepted {
        let key = dedup_bucket_key(&eval.candidate, eval.release_type);
        match deduped.get_mut(&key) {
            Some(prev) => {
                let score_diff = eval.candidate.confidence_score - prev.candidate.confidence_score;
                if score_diff > 0.02
                    || (score_diff.abs() <= 0.02
                        && candidate_richness(&eval.candidate) > candidate_richness(&prev.candidate))
                {
                    *prev = eval;
                }
            }
            None => {
                deduped.insert(key, eval);
            }
        }
    }

    let mut evaluations: Vec<CandidateEvaluation> = deduped.into_values().collect();

    // Priorité stricte Album > Single (même artiste, même titre, durée cohérente à ±3 s)
    let single_scores: Vec<(String, String, Option<u64>, f32)> = evaluations
        .iter()
        .filter(|e| e.release_type == ReleaseType::Single)
        .map(|e| {
            (
                normalize_for_match_unicode(&extract_primary_artist(&e.candidate.artist)),
                normalize_for_match_unicode(&strip_feat_from_title(&e.candidate.title)),
                e.candidate.duration_secs,
                e.candidate.confidence_score,
            )
        })
        .collect();

    for eval in &mut evaluations {
        if eval.release_type != ReleaseType::Album {
            continue;
        }
        let a_key = normalize_for_match_unicode(&extract_primary_artist(&eval.candidate.artist));
        let t_key = normalize_for_match_unicode(&strip_feat_from_title(&eval.candidate.title));

        for (sa, st, sdur, sscore) in &single_scores {
            if *sa == a_key && *st == t_key {
                let duration_coherent = match (eval.candidate.duration_secs, *sdur) {
                    (Some(d1), Some(d2)) => {
                        d1.abs_diff(d2) <= ALBUM_OVER_SINGLE_DURATION_TOLERANCE_SECS
                    }
                    _ => true,
                };
                if duration_coherent && eval.candidate.confidence_score <= *sscore + 0.04 {
                    eval.candidate.confidence_score = (*sscore + 0.05).min(0.99);
                    eval.breakdown.final_score = eval.candidate.confidence_score;
                }
            }
        }
    }

    evaluations.sort_by(|a, b| {
        b.candidate
            .confidence_score
            .total_cmp(&a.candidate.confidence_score)
            .then_with(|| {
                let rank_type = |rt: ReleaseType| match rt {
                    ReleaseType::Album | ReleaseType::Soundtrack => 0u8,
                    ReleaseType::Ep => 1,
                    ReleaseType::Single => 2,
                    ReleaseType::Live => 3,
                    ReleaseType::Unknown => 4,
                    ReleaseType::Compilation => 5,
                };
                rank_type(a.release_type).cmp(&rank_type(b.release_type))
            })
            .then_with(|| candidate_richness(&b.candidate).cmp(&candidate_richness(&a.candidate)))
    });

    // Vérification d'ambiguïté multi-artistes quand aucun artiste/album local n'était fourni
    let ambiguous_no_artist = if query.primary_artist.is_none() && query.album_hint.is_none() {
        let mut distinct_artists: Vec<String> = Vec::new();
        for e in evaluations
            .iter()
            .filter(|e| e.candidate.confidence_score >= AUTO_MATCH_THRESHOLD - 0.05)
        {
            let norm = normalize_for_match_unicode(&extract_primary_artist(&e.candidate.artist));
            if !norm.is_empty() && !distinct_artists.contains(&norm) {
                distinct_artists.push(norm);
            }
        }
        distinct_artists.len() > 1
    } else {
        false
    };

    let auto_match = if !ambiguous_no_artist {
        evaluations
            .first()
            .filter(|e| e.auto_match_eligible)
            .map(|e| e.candidate.clone())
    } else {
        None
    };

    let ranked_candidates = evaluations
        .into_iter()
        .take(max_results)
        .map(|e| e.candidate)
        .collect();

    ArbitrationResult {
        auto_match,
        ranked_candidates,
        rejected_count,
        blocked_by_live_guard,
    }
}

/// Filtre strict dédié au Tier 3 (YouTube / SoundCloud via `yt-dlp`) — Issue #84 :
/// - Écart de durée strict ≤ ±15 s lorsque la durée locale est connue (bloque OST 48:56 / mukbang 24:00).
/// - Seuil minimal de mots-clés communs entre la requête et le candidat.
pub fn filter_tier3_candidates(
    query: &NormalizedQuery,
    candidates: Vec<TrackCandidate>,
) -> Vec<TrackCandidate> {
    let title_norm = normalize_for_match_unicode(&query.clean_title);
    let title_tokens = significant_tokens(&title_norm);
    let query_lower = query.api_query.to_ascii_lowercase();
    let allows_long_video = query_lower.contains("full album")
        || query_lower.contains("concert")
        || query_lower.contains("mix")
        || query_lower.contains("set");

    candidates
        .into_iter()
        .filter(|cand| {
            // 1. Filtre strict de durée (±15 s si durée locale connue)
            if let Some(local_dur) = query.duration_secs {
                let Some(cand_dur) = cand.duration_secs else {
                    return false;
                };
                if local_dur.abs_diff(cand_dur) > MAX_DURATION_DELTA_SECS {
                    return false;
                }
            } else if !allows_long_video && cand.duration_secs.is_some_and(|d| d > 1200) {
                // Sans durée locale connue, bloquer les vidéos > 20 min (OST complètes / mukbangs)
                return false;
            }

            // 2. Filtre minimal de mots-clés communs sur le titre (+ artiste)
            let cand_combined = normalize_for_match_unicode(&format!("{} {}", cand.artist, cand.title));
            let cand_tokens = significant_tokens(&cand_combined);

            if !title_tokens.is_empty() {
                let common = title_tokens
                    .iter()
                    .filter(|&&qt| {
                        cand_tokens.iter().any(|&ct| {
                            qt == ct
                                || (qt.len() >= 4
                                    && ct.len() >= 4
                                    && normalized_levenshtein(qt, ct) >= 0.80)
                        })
                    })
                    .count();
                let required = if title_tokens.len() == 1 {
                    1
                } else {
                    title_tokens.len().div_ceil(2)
                };
                if common < required {
                    return false;
                }
            }

            // 3. Rejeter les candidats sans rapport réel sur le titre
            let title_sim = fuzzy_token_similarity(&query.clean_title, &strip_feat_from_title(&cand.title))
                .max(fuzzy_token_similarity(&query.clean_title, &cand.title));
            title_sim >= MIN_TITLE_SIMILARITY
        })
        .collect()
}

/// Helper pour construire un `LocalAlbumContext` unitaire dans les tests ou cas isolés.
pub fn make_live_album_context(album_name: &str, track_count: usize, median_duration_secs: u64) -> LocalAlbumContext {
    LocalAlbumContext {
        album_name: Some(album_name.to_string()),
        folder_name: Some(album_name.to_string()),
        track_count_in_group: track_count,
        median_duration_secs: Some(median_duration_secs),
        is_live_album: true,
        live_track_count_in_group: track_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identification::normalizer::build_normalized_query;
    use crate::models::ExistingTrackTags;
    use std::path::Path;

    fn make_cand(
        artist: &str,
        album_artist: &str,
        title: &str,
        album: &str,
        duration_secs: Option<u64>,
        release_type: Option<ReleaseType>,
        source: MetadataSource,
    ) -> TrackCandidate {
        TrackCandidate {
            title: title.to_string(),
            artist: artist.to_string(),
            album_artist: album_artist.to_string(),
            album: album.to_string(),
            track_number: Some(1),
            track_total: if release_type == Some(ReleaseType::Single) {
                Some(1)
            } else {
                Some(12)
            },
            disc_number: Some(1),
            disc_total: Some(1),
            year: Some(2024),
            genre: Some("Pop".to_string()),
            artwork_url: Some("https://cdn.example.com/1000x1000.jpg".to_string()),
            is_compilation: release_type == Some(ReleaseType::Compilation),
            storefront: "Deezer".to_string(),
            confidence_score: 0.85,
            source: Some(source),
            platform: Some("Deezer".to_string()),
            duration_secs,
            bpm: None,
            release_type,
            album_id: None,
        }
    }

    #[test]
    fn hard_rejects_off_topic_candidates_like_majoras_mask_and_choque_noise() {
        // Cas 1 : Majora's Mask sur Super Mario 64 (Cave Dungeon)
        let mario_q = build_normalized_query(
            Path::new("/Music/Super Mario 64/1-45. Cave Dungeon.mp3"),
            &ExistingTrackTags {
                title: Some("Cave Dungeon".to_string()),
                album: Some("Super Mario 64".to_string()),
                duration_secs: Some(225),
                ..Default::default()
            },
            None,
        );
        let majora = make_cand(
            "Koji Kondo",
            "Koji Kondo",
            "Majora's Mask",
            "The Legend of Zelda: Majora's Mask",
            Some(220),
            Some(ReleaseType::Soundtrack),
            MetadataSource::Deezer,
        );
        let res = arbitrate_candidates(&mario_q, vec![majora], 6);
        assert!(res.auto_match.is_none());
        assert!(res.ranked_candidates.is_empty());
        assert_eq!(res.rejected_count, 1);

        // Cas 2 : Da Me / Fiebre / Hookah sur 12 Choque.mp3
        let choque_q = build_normalized_query(
            Path::new("/Downloads/12 Choque.mp3"),
            &ExistingTrackTags {
                artist: Some("Bad Gyal".to_string()),
                title: Some("Choque".to_string()),
                duration_secs: Some(190),
                ..Default::default()
            },
            None,
        );
        let noise = vec![
            make_cand("Bad Gyal", "Bad Gyal", "Da Me", "La Joia", Some(192), Some(ReleaseType::Album), MetadataSource::Deezer),
            make_cand("Bad Gyal", "Bad Gyal", "Fiebre", "Slow Wine Mixtape", Some(191), Some(ReleaseType::Album), MetadataSource::Deezer),
            make_cand("Bad Gyal", "Bad Gyal", "Hookah", "Hookah - Single", Some(189), Some(ReleaseType::Single), MetadataSource::Deezer),
        ];
        let choque_res = arbitrate_candidates(&choque_q, noise, 6);
        assert!(choque_res.auto_match.is_none());
        assert!(choque_res.ranked_candidates.is_empty());
        assert_eq!(choque_res.rejected_count, 3);
    }

    #[test]
    fn prioritizes_studio_album_over_single_without_deduplicating_them() {
        let q = build_normalized_query(
            Path::new("/Downloads/Bad Gyal - Chulo pt.2.mp3"),
            &ExistingTrackTags {
                duration_secs: Some(219),
                ..Default::default()
            },
            None,
        );

        let single = make_cand(
            "Bad Gyal",
            "Bad Gyal",
            "Chulo pt.2 (feat. Tokischa & Young Miko)",
            "Chulo pt.2 - Single",
            Some(220), // ±1 s
            Some(ReleaseType::Single),
            MetadataSource::Deezer,
        );
        let album = make_cand(
            "Bad Gyal",
            "Bad Gyal",
            "Chulo pt.2 (feat. Tokischa & Young Miko)",
            "La Joia",
            Some(219),
            Some(ReleaseType::Album),
            MetadataSource::AppleMusic,
        );

        let res = arbitrate_candidates(&q, vec![single, album], 6);
        assert_eq!(res.ranked_candidates.len(), 2, "Single and Album must NEVER be deduplicated together");
        assert_eq!(res.ranked_candidates[0].release_type, Some(ReleaseType::Album));
        assert_eq!(res.ranked_candidates[0].album, "La Joia");
        assert_eq!(res.ranked_candidates[1].release_type, Some(ReleaseType::Single));
        assert_eq!(res.ranked_candidates[1].album, "Chulo pt.2 - Single");
        assert!(
            res.ranked_candidates[0].confidence_score > res.ranked_candidates[1].confidence_score
        );
        assert_eq!(res.auto_match.as_ref().unwrap().album, "La Joia");
    }

    #[test]
    fn penalizes_dj_compilations_mixed_sets_and_third_party_covers() {
        // 1. Raï RnB Party by DJ Kim vs studio album pour Shay
        let shay_q = build_normalized_query(
            Path::new("/Downloads/Shay - Jolie.mp3"),
            &ExistingTrackTags {
                duration_secs: Some(188),
                ..Default::default()
            },
            None,
        );
        let dj_comp = make_cand(
            "Shay",
            "DJ Kim",
            "Jolie",
            "Raï RnB Party by DJ Kim",
            Some(188),
            Some(ReleaseType::Album),
            MetadataSource::Deezer,
        );
        let studio = make_cand(
            "Shay",
            "Shay",
            "Jolie",
            "Antidote",
            Some(188),
            Some(ReleaseType::Album),
            MetadataSource::Deezer,
        );
        let res_shay = arbitrate_candidates(&shay_q, vec![dj_comp, studio], 6);
        assert_eq!(res_shay.ranked_candidates[0].album, "Antidote");
        assert_eq!(res_shay.auto_match.as_ref().unwrap().album, "Antidote");

        // 2. AFROSTYLE MIX [Mixed] pour 1T1
        let t1_q = build_normalized_query(
            Path::new("/Downloads/1T1 - Paris.mp3"),
            &ExistingTrackTags {
                duration_secs: Some(175),
                ..Default::default()
            },
            None,
        );
        let dj_mix = make_cand(
            "1T1",
            "Various Artists",
            "Paris [Mixed]",
            "AFROSTYLE MIX",
            Some(175),
            None,
            MetadataSource::AppleMusic,
        );
        let eval_mix = evaluate_candidate(&t1_q, &dj_mix);
        assert!(!eval_mix.auto_match_eligible);
        assert!(!eval_mix.accepted || eval_mix.breakdown.penalty_total >= 0.40);

        // 3. The Greatest Bits (reprise Nintendo DSi Shop) & Mario Torres (reprise Lady Gaga)
        let dsi_q = build_normalized_query(
            Path::new("/Downloads/Nintendo DSi Shop.mp3"),
            &ExistingTrackTags {
                duration_secs: Some(92),
                ..Default::default()
            },
            None,
        );
        let greatest_bits = make_cand(
            "The Greatest Bits",
            "The Greatest Bits",
            "Nintendo DSi Shop",
            "Video Game Covers 2026",
            Some(92),
            Some(ReleaseType::Album),
            MetadataSource::Deezer,
        );
        let eval_gb = evaluate_candidate(&dsi_q, &greatest_bits);
        assert!(!eval_gb.auto_match_eligible);
        assert!(!eval_gb.accepted);

        let btw_q = build_normalized_query(
            Path::new("/Downloads/Lady Gaga - Born This Way (Instrumental).mp3"),
            &ExistingTrackTags {
                duration_secs: Some(260),
                ..Default::default()
            },
            None,
        );
        let mario_torres = make_cand(
            "Mario Torres",
            "Mario Torres",
            "Born This Way (Instrumental)",
            "Pop Instrumentals",
            Some(260),
            Some(ReleaseType::Album),
            MetadataSource::Deezer,
        );
        let eval_mt = evaluate_candidate(&btw_q, &mario_torres);
        assert!(!eval_mt.accepted);
        assert_eq!(eval_mt.rejection_reason, Some(RejectionReason::ArtistMismatch));
    }

    #[test]
    fn rejects_part_number_mismatch_and_protects_live_concert_album_cohesion() {
        // Part I != Pt. 2
        let p1_q = build_normalized_query(
            Path::new("/Downloads/Artist - Symphony (Part I).mp3"),
            &ExistingTrackTags {
                duration_secs: Some(240),
                ..Default::default()
            },
            None,
        );
        let pt2_cand = make_cand(
            "Artist",
            "Artist",
            "Symphony Pt. 2",
            "Symphony",
            Some(240),
            Some(ReleaseType::Album),
            MetadataSource::Deezer,
        );
        let eval_part = evaluate_candidate(&p1_q, &pt2_cand);
        assert!(!eval_part.accepted);
        assert_eq!(
            eval_part.rejection_reason,
            Some(RejectionReason::PartNumberMismatch {
                local_part: 1,
                candidate_part: 2
            })
        );

        // Garde-fou live : 13 pistes de The Chromatica Ball (6:18 - 8:03)
        let live_ctx = make_live_album_context("The Chromatica Ball", 13, 425);
        let live_track_q = build_normalized_query(
            Path::new("/Music/Lady Gaga/The Chromatica Ball/01 Bad Romance.mp3"),
            &ExistingTrackTags {
                artist: Some("Lady Gaga".to_string()),
                album: Some("The Chromatica Ball".to_string()),
                title: Some("Bad Romance".to_string()),
                duration_secs: Some(418), // 6:58
                ..Default::default()
            },
            Some(live_ctx),
        );
        let studio_bad_romance = make_cand(
            "Lady Gaga",
            "Lady Gaga",
            "Bad Romance",
            "The Fame Monster",
            Some(294), // 4:54
            Some(ReleaseType::Album),
            MetadataSource::Deezer,
        );
        let studio_same_duration = make_cand(
            "Lady Gaga",
            "Lady Gaga",
            "Bad Romance",
            "The Fame Monster",
            Some(418), // même durée hypothétique -> toujours bloqué par la cohésion live !
            Some(ReleaseType::Album),
            MetadataSource::Deezer,
        );
        let res_live = arbitrate_candidates(
            &live_track_q,
            vec![studio_bad_romance, studio_same_duration],
            6,
        );
        assert!(res_live.auto_match.is_none());
        assert!(res_live.ranked_candidates.is_empty());
        assert!(res_live.blocked_by_live_guard);
    }

    #[test]
    fn filters_tier3_youtube_by_strict_duration_and_common_keywords() {
        let short_q = build_normalized_query(
            Path::new("/Downloads/008 - Pause Menu.mp3"),
            &ExistingTrackTags {
                title: Some("Pause Menu".to_string()),
                duration_secs: Some(35), // 0:35
                ..Default::default()
            },
            None,
        );

        let full_ost = make_cand(
            "Nintendo OST",
            "Nintendo OST",
            "Pause Menu Full OST",
            "Full OST",
            Some(48 * 60 + 56), // 48:56 -> rejeté !
            None,
            MetadataSource::YtDlp,
        );
        let mukbang = make_cand(
            "Food Channel",
            "Food Channel",
            "Spicy Noodles Mukbang",
            "YouTube",
            Some(24 * 60), // 24:00 -> rejeté !
            None,
            MetadataSource::YtDlp,
        );
        let off_topic_same_len = make_cand(
            "Random",
            "Random",
            "Cat Meowing Compilation",
            "YouTube",
            Some(36), // bonne durée mais aucun mot-clé commun -> rejeté !
            None,
            MetadataSource::YtDlp,
        );
        let valid_clip = make_cand(
            "Nintendo",
            "Nintendo",
            "Pause Menu",
            "OST",
            Some(38), // delta 3s <= 15s + mots-clés communs -> accepté !
            None,
            MetadataSource::YtDlp,
        );

        let kept = filter_tier3_candidates(
            &short_q,
            vec![full_ost, mukbang, off_topic_same_len, valid_clip],
        );
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].title, "Pause Menu");
        assert_eq!(kept[0].duration_secs, Some(38));
    }
}
