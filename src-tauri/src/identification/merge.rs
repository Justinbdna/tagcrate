//! Module 4 : Fusion non destructive, anti-fragmentation iOS (`Album Artist` + audit
//! de cohérence par album pré-export) et intégrité des tags / sanitisation Windows (#84, #86).

use std::collections::HashMap;

use crate::identification::normalizer::{
    clean_filename_stem_nfc, clean_genre, extract_part_number, is_generic_artist_placeholder,
    normalize_for_match_unicode, normalize_text_nfc, split_primary_and_featurings, to_nfc,
};
use crate::models::{
    AlbumConsistencyIssue, AlbumConsistencyReport, AudioTrackItem, ExistingTrackTags,
    MetadataSource, TrackMetadata,
};
use crate::tagger::rules::{
    RawMetadataInput, detect_all_protected_keywords, enforce_nomenclature_rules,
    extract_primary_artist, extract_protected_variant_segments, is_compilation_artist_value,
    looks_like_dirty_tag, normalize_track_metadata, split_artist_title,
};

fn non_empty_clean(raw: Option<&str>) -> Option<String> {
    raw.map(normalize_text_nfc)
        .filter(|s| !s.is_empty() && !looks_like_dirty_tag(s))
}

fn is_valid_local_text(raw: Option<&str>) -> Option<String> {
    non_empty_clean(raw).filter(|s| !is_generic_artist_placeholder(s))
}

fn is_generic_album(value: &str) -> bool {
    if value.trim().is_empty() {
        return true;
    }
    matches!(
        normalize_for_match_unicode(value).as_str(),
        "unknown" | "unknown album" | "album inconnu" | "untitled"
    )
}

/// Garanti un `Album Artist` strictement mono-artiste (artiste principal de l'album uniquement,
/// jamais la chaîne de featurings) afin d'éliminer la fragmentation d'albums dans iOS Musique.
pub fn resolve_ios_safe_album_artist(
    candidate_album_artist: Option<&str>,
    primary_artist: &str,
    is_compilation: bool,
) -> String {
    if is_compilation {
        return "Various Artists".to_string();
    }

    if let Some(raw_col) = candidate_album_artist.and_then(|s| non_empty_clean(Some(s))) {
        if is_compilation_artist_value(&raw_col) {
            return "Various Artists".to_string();
        }
        if !is_generic_artist_placeholder(&raw_col) {
            let primary = extract_primary_artist(&raw_col);
            if !primary.is_empty() && !is_generic_artist_placeholder(&primary) {
                return to_nfc(&primary);
            }
        }
    }

    let primary = extract_primary_artist(primary_artist);
    if !primary.is_empty() {
        to_nfc(&primary)
    } else {
        to_nfc(primary_artist)
    }
}

/// Préserve les featurings locaux (`Killah (feat. Gesaffelstein)`, `The Lady Is A Tramp (feat. Lady Gaga)`)
/// lorsqu'une source externe les omet, sans créer de doublon.
fn restore_missing_local_featurings(
    local: &ExistingTrackTags,
    incoming_title: &str,
    incoming_artist: &str,
) -> String {
    let local_title = local.title.as_deref().unwrap_or("");
    let (_, local_feats, _) = split_primary_and_featurings(local.artist.as_deref(), local_title);
    if local_feats.is_empty() {
        return to_nfc(incoming_title);
    }

    let (inc_primary, inc_feats, _) =
        split_primary_and_featurings(Some(incoming_artist), incoming_title);
    let inc_title_norm = normalize_for_match_unicode(incoming_title);
    let inc_artist_norm = normalize_for_match_unicode(incoming_artist);
    let inc_primary_norm = inc_primary
        .as_deref()
        .map(normalize_for_match_unicode)
        .unwrap_or_default();

    let mut missing: Vec<String> = Vec::new();
    for lf in local_feats {
        let lf_norm = normalize_for_match_unicode(&lf);
        if lf_norm.is_empty()
            || lf_norm == inc_primary_norm
            || inc_title_norm.contains(&lf_norm)
            || inc_artist_norm.contains(&lf_norm)
            || inc_feats
                .iter()
                .any(|f| normalize_for_match_unicode(f) == lf_norm)
        {
            continue;
        }
        missing.push(lf);
    }

    if missing.is_empty() {
        return to_nfc(incoming_title);
    }

    let joined = match missing.len() {
        1 => missing[0].clone(),
        2 => format!("{} & {}", missing[0], missing[1]),
        _ => {
            let last = missing.last().cloned().unwrap_or_default();
            let head = missing[..missing.len() - 1].join(", ");
            format!("{head} & {last}")
        }
    };

    format!("{} (feat. {joined})", incoming_title.trim())
}

/// Préserve un marqueur de partie local (`Part I`, `Pt. 2`) si la source entrante l'a tronqué.
fn restore_missing_part_marker(local: &ExistingTrackTags, incoming_title: &str) -> String {
    let Some(local_title) = local.title.as_deref() else {
        return to_nfc(incoming_title);
    };
    let Some(local_part) = extract_part_number(local_title) else {
        return to_nfc(incoming_title);
    };
    if extract_part_number(incoming_title).is_some() {
        return to_nfc(incoming_title);
    }
    format!("{} ({})", incoming_title.trim(), local_part.raw_label)
}

fn display_label_for_protected_keyword(kw: &str) -> &'static str {
    match kw {
        "work tape" => "Work Tape",
        "sped up" => "Sped Up",
        "slowed" => "Slowed",
        "nightcore" => "Nightcore",
        "remix" => "Remix",
        "mashup" => "Mashup",
        "acapella" => "Acapella",
        "instrumental" => "Instrumental",
        "acoustic" => "Acoustic",
        "alternate" => "Alternate",
        "unreleased" => "Unreleased",
        "demo" => "Demo",
        "live" => "Live",
        "piano" => "Piano",
        "reverb" => "Reverb",
        "chopped" => "Chopped",
        "edit" => "Edit",
        "version" => "Version",
        "mix" => "Mix",
        "vip" => "VIP",
        _ => "Version",
    }
}

/// Verrouille la préservation des marqueurs de variante protégée (`(Demo)`, `[Work Tape]`,
/// `(Alternate Mix)`, `Unreleased`, `Live`, `Instrumental`, etc.) lors de la fusion (#88) :
/// aucun résultat API studio ne peut effacer ou remplacer un suffixe de variante local.
fn restore_missing_protected_variant(local: &ExistingTrackTags, incoming_title: &str) -> String {
    let Some(local_title) = local.title.as_deref() else {
        return to_nfc(incoming_title);
    };
    let local_keywords = detect_all_protected_keywords(local_title);
    if local_keywords.is_empty() {
        return to_nfc(incoming_title);
    }

    let mut result = to_nfc(incoming_title).trim().to_string();
    let incoming_keywords = detect_all_protected_keywords(&result);
    let mut missing: Vec<&'static str> = local_keywords
        .into_iter()
        .filter(|kw| !incoming_keywords.contains(kw))
        .collect();

    if missing.is_empty() {
        return result;
    }

    // 1. Restaurer prioritairement les segments d'origine entre `()` ou `[]`
    //    (ex. `(Demo)`, `[Work Tape]`, `(Alternate Mix)`, `(Unreleased)`).
    let segments = extract_protected_variant_segments(local_title);
    for seg in segments {
        let seg_kws = detect_all_protected_keywords(&seg);
        if seg_kws.iter().any(|kw| missing.contains(kw)) {
            result = format!("{result} {seg}");
            missing.retain(|kw| !seg_kws.contains(kw));
        }
    }

    // 2. Si un marqueur était hors parenthèses (ex. `Song - Demo` ou `Unreleased`),
    //    l'attacher proprement pour ne jamais perdre l'identité de la variante.
    for kw in missing {
        let label = display_label_for_protected_keyword(kw);
        result = format!("{result} ({label})");
    }

    to_nfc(&result)
}

/// Fusion strictement non destructive entre les tags locaux existants et une métadonnée
/// entrante (ex. Deezer / Apple Music / MusicBrainz) :
/// - Normalisation **Unicode NFC** systématique sur tous les champs texte.
/// - Ne jamais écraser un champ local valide (`track_number`, `track_total`, `disc_number`,
///   `disc_total`, `year`, `genre`, `bpm`, `initial_key`, `lyrics`, `synced_lyrics`, `feat.`)
///   par `None`, une chaîne vide ou `"Genre Inconnu"`.
/// - Garantit `album_artist` = artiste principal uniquement (anti-fragmentation iOS).
pub fn merge_metadata_non_destructively(
    local: &ExistingTrackTags,
    incoming: &TrackMetadata,
) -> TrackMetadata {
    let incoming_title = non_empty_clean(Some(&incoming.title))
        .filter(|s| !normalize_for_match_unicode(s).eq("untitled"));
    let local_title = non_empty_clean(local.title.as_deref());
    let base_title = incoming_title
        .or(local_title)
        .unwrap_or_else(|| "Untitled".to_string());

    let incoming_artist = is_valid_local_text(Some(&incoming.artist));
    let local_artist = is_valid_local_text(local.artist.as_deref())
        .or_else(|| is_valid_local_text(local.album_artist.as_deref()));
    let base_artist = incoming_artist
        .or(local_artist)
        .unwrap_or_else(|| "Unknown Artist".to_string());

    // Intégrité des featurings, numéros de partie et marqueurs de variante protégée (#88)
    let title_with_part = restore_missing_part_marker(local, &base_title);
    let title_with_feats = restore_missing_local_featurings(local, &title_with_part, &base_artist);
    let title_with_variant = restore_missing_protected_variant(local, &title_with_feats);

    let incoming_album = non_empty_clean(Some(&incoming.album)).filter(|s| !is_generic_album(s));
    let local_album = non_empty_clean(local.album.as_deref()).filter(|s| !is_generic_album(s));
    let merged_album = incoming_album.or(local_album);

    let raw_album_artist = non_empty_clean(Some(&incoming.album_artist))
        .filter(|s| !is_generic_artist_placeholder(s) || is_compilation_artist_value(s))
        .or_else(|| is_valid_local_text(local.album_artist.as_deref()));

    let merged_genre = clean_genre(incoming.genre.as_deref())
        .or_else(|| clean_genre(local.genre.as_deref()));

    let merged_track_number = incoming
        .track_number
        .filter(|&n| n > 0)
        .or_else(|| local.track_number.filter(|&n| n > 0));
    let merged_track_total = incoming
        .track_total
        .filter(|&n| n > 0)
        .or_else(|| local.track_total.filter(|&n| n > 0));
    let merged_disc_number = incoming
        .disc_number
        .filter(|&n| n > 0)
        .or_else(|| local.disc_number.filter(|&n| n > 0));
    let merged_disc_total = incoming
        .disc_total
        .filter(|&n| n > 0)
        .or_else(|| local.disc_total.filter(|&n| n > 0));
    let merged_year = incoming
        .year
        .filter(|y| (1900..=2100).contains(y))
        .or_else(|| local.year.filter(|y| (1900..=2100).contains(y)));
    let merged_bpm = incoming
        .bpm
        .filter(|b| (20..=300).contains(b))
        .or_else(|| local.bpm.filter(|b| (20..=300).contains(b)));
    let merged_key = non_empty_clean(incoming.initial_key.as_deref())
        .or_else(|| non_empty_clean(local.initial_key.as_deref()));
    let merged_lyrics = incoming
        .lyrics
        .as_deref()
        .map(to_nfc)
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            local
                .lyrics
                .as_deref()
                .map(to_nfc)
                .filter(|s| !s.trim().is_empty())
        });
    let merged_synced_lyrics = incoming
        .synced_lyrics
        .as_deref()
        .map(to_nfc)
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            local
                .synced_lyrics
                .as_deref()
                .map(to_nfc)
                .filter(|s| !s.trim().is_empty())
        });

    let mut normalized = normalize_track_metadata(RawMetadataInput {
        title: title_with_variant,
        artist: base_artist,
        collection_artist: raw_album_artist,
        album: merged_album,
        track_number: merged_track_number,
        track_total: merged_track_total,
        disc_number: merged_disc_number,
        disc_total: merged_disc_total,
        year: merged_year,
        genre: merged_genre,
        artwork_url: incoming
            .artwork_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        is_compilation: incoming.is_compilation,
        source: incoming.source.clone().unwrap_or(MetadataSource::Manual),
    });

    // Garantir NFC + Album Artist mono-artiste + aucun "Genre Inconnu"
    normalized.title = to_nfc(&normalized.title);
    normalized.artist = to_nfc(&normalized.artist);
    normalized.album = to_nfc(&normalized.album);
    normalized.album_artist = resolve_ios_safe_album_artist(
        Some(&normalized.album_artist),
        &normalized.artist,
        normalized.is_compilation,
    );
    normalized.genre = clean_genre(normalized.genre.as_deref());
    normalized.source = incoming.source.clone();
    normalized.bpm = merged_bpm;
    normalized.initial_key = merged_key;
    normalized.lyrics = merged_lyrics;
    normalized.synced_lyrics = merged_synced_lyrics;

    normalized
}

/// Vérifie si un fichier dispose déjà de métadonnées locales et d'une pochette complètes
/// (condition du raccourci UI « Conserver les tags locaux » — Issue #86).
pub fn has_complete_local_metadata(local: &ExistingTrackTags, has_artwork: bool) -> bool {
    let has_title = non_empty_clean(local.title.as_deref()).is_some();
    let has_artist = is_valid_local_text(local.artist.as_deref()).is_some();
    let has_album = non_empty_clean(local.album.as_deref())
        .is_some_and(|a| !is_generic_album(&a));
    let has_cover = has_artwork
        || local
            .embedded_artwork_path
            .as_deref()
            .is_some_and(|p| !p.trim().is_empty());

    has_title && has_artist && has_album && has_cover
}

/// Construit un `TrackMetadata` propre à partir des tags locaux existants (bouton « Conserver les tags locaux »).
pub fn build_metadata_from_local_tags(
    local: &ExistingTrackTags,
    fallback_file_name: &str,
) -> TrackMetadata {
    let cleaned_stem = clean_filename_stem_nfc(fallback_file_name);
    let (stem_artist, stem_title) = match split_artist_title(&cleaned_stem) {
        Some((a, t)) => (Some(a), t),
        None => (None, cleaned_stem),
    };

    let title = non_empty_clean(local.title.as_deref()).unwrap_or(stem_title);
    let artist = is_valid_local_text(local.artist.as_deref())
        .or_else(|| is_valid_local_text(local.album_artist.as_deref()))
        .or(stem_artist)
        .unwrap_or_else(|| "Unknown Artist".to_string());
    let album = non_empty_clean(local.album.as_deref()).filter(|a| !is_generic_album(a));
    let album_artist = resolve_ios_safe_album_artist(
        local.album_artist.as_deref(),
        &artist,
        local.is_compilation.unwrap_or(false),
    );

    let mut meta = enforce_nomenclature_rules(&TrackMetadata {
        title,
        artist,
        album_artist,
        album: album.unwrap_or_default(),
        track_number: local.track_number,
        track_total: local.track_total,
        disc_number: local.disc_number,
        disc_total: local.disc_total,
        year: local.year,
        genre: clean_genre(local.genre.as_deref()),
        artwork_url: None,
        is_compilation: local.is_compilation.unwrap_or(false),
        source: Some(MetadataSource::Manual),
        lyrics: local.lyrics.clone(),
        synced_lyrics: local.synced_lyrics.clone(),
        bpm: local.bpm,
        initial_key: local.initial_key.clone(),
    });
    meta.title = to_nfc(&meta.title);
    meta.artist = to_nfc(&meta.artist);
    meta.album_artist = to_nfc(&meta.album_artist);
    meta.album = to_nfc(&meta.album);
    meta.genre = clean_genre(meta.genre.as_deref());
    meta
}

/// Entrée minimale pour l'audit de cohérence pré-export par album.
#[derive(Debug, Clone)]
pub struct AlbumAuditTrack {
    pub id: String,
    pub album: String,
    pub album_artist: String,
    pub genre: Option<String>,
    pub parent_folder: Option<String>,
}

fn pick_majority_value(values: &[String], prefer_primary_artist: bool) -> String {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for v in values {
        let candidate = if prefer_primary_artist && !is_compilation_artist_value(v) {
            to_nfc(&extract_primary_artist(v))
        } else {
            to_nfc(v)
        };
        if !candidate.is_empty() {
            *counts.entry(candidate).or_insert(0) += 1;
        }
    }
    counts
        .into_iter()
        .max_by(|(val_a, count_a), (val_b, count_b)| {
            count_a
                .cmp(count_b)
                .then_with(|| val_a.len().cmp(&val_b.len()).reverse())
                .then_with(|| val_b.cmp(val_a))
        })
        .map(|(val, _)| val)
        .unwrap_or_default()
}

/// Contrôle de cohérence pré-export par album (#86) :
/// détecte les divergences d'`album_artist`, d'`album` (casse/accents) ou de `genre`
/// (ex. `Latin` vs `Latino`) au sein d'un même album afin d'éviter la fragmentation iOS.
pub fn audit_album_consistency(tracks: &[AlbumAuditTrack]) -> AlbumConsistencyReport {
    let mut groups: HashMap<String, Vec<&AlbumAuditTrack>> = HashMap::new();

    for track in tracks {
        let alb_norm = normalize_for_match_unicode(&track.album);
        if alb_norm.is_empty() {
            continue;
        }
        groups.entry(alb_norm).or_default().push(track);
    }

    let mut issues: Vec<AlbumConsistencyIssue> = Vec::new();
    let mut albums_checked = 0usize;

    let mut sorted_keys: Vec<String> = groups.keys().cloned().collect();
    sorted_keys.sort();

    for album_key in sorted_keys {
        let members = &groups[&album_key];
        if members.len() < 2 {
            continue;
        }
        albums_checked += 1;

        let all_ids: Vec<String> = members.iter().map(|t| t.id.clone()).collect();
        let raw_albums: Vec<String> = members.iter().map(|t| to_nfc(t.album.trim())).collect();
        let album_display = pick_majority_value(&raw_albums, false);

        // 1. Divergence `album_artist` (cause n°1 de fragmentation sur iOS Musique)
        let raw_album_artists: Vec<String> = members
            .iter()
            .map(|t| to_nfc(t.album_artist.trim()))
            .filter(|s| !s.is_empty())
            .collect();
        let mut distinct_aa: Vec<String> = Vec::new();
        for aa in &raw_album_artists {
            if !distinct_aa.contains(aa) {
                distinct_aa.push(aa.clone());
            }
        }
        if distinct_aa.len() > 1 {
            let recommended = pick_majority_value(&raw_album_artists, true);
            issues.push(AlbumConsistencyIssue {
                album_key: album_key.clone(),
                album_display: album_display.clone(),
                field: "album_artist".to_string(),
                values: distinct_aa,
                recommended_value: recommended,
                affected_track_ids: all_ids.clone(),
            });
        }

        // 2. Divergence `album` (accents / casse / espaces ex. "Más Cara" vs "Mas Cara")
        let mut distinct_alb: Vec<String> = Vec::new();
        for alb in &raw_albums {
            if !alb.is_empty() && !distinct_alb.contains(alb) {
                distinct_alb.push(alb.clone());
            }
        }
        if distinct_alb.len() > 1 {
            issues.push(AlbumConsistencyIssue {
                album_key: album_key.clone(),
                album_display: album_display.clone(),
                field: "album".to_string(),
                values: distinct_alb,
                recommended_value: album_display.clone(),
                affected_track_ids: all_ids.clone(),
            });
        }

        // 3. Divergence `genre` (ex. "Latin" vs "Latino", ou "Pop" vs "Dance")
        let raw_genres: Vec<String> = members
            .iter()
            .filter_map(|t| t.genre.as_deref().map(str::trim).filter(|s| !s.is_empty()))
            .map(to_nfc)
            .collect();
        let mut distinct_genres: Vec<String> = Vec::new();
        for g in &raw_genres {
            if !distinct_genres.contains(g) {
                distinct_genres.push(g.clone());
            }
        }
        if distinct_genres.len() > 1 {
            let canonical_genres: Vec<String> = raw_genres
                .iter()
                .filter_map(|g| clean_genre(Some(g)))
                .collect();
            let recommended = if !canonical_genres.is_empty() {
                pick_majority_value(&canonical_genres, false)
            } else {
                pick_majority_value(&raw_genres, false)
            };
            issues.push(AlbumConsistencyIssue {
                album_key: album_key.clone(),
                album_display: album_display.clone(),
                field: "genre".to_string(),
                values: distinct_genres,
                recommended_value: recommended,
                affected_track_ids: all_ids.clone(),
            });
        }
    }

    let has_issues = !issues.is_empty();
    AlbumConsistencyReport {
        total_albums_checked: albums_checked,
        issues,
        has_issues,
    }
}

/// Audite la cohérence album directement depuis une liste d'`AudioTrackItem` (commande Tauri).
pub fn audit_audio_tracks_consistency(tracks: &[AudioTrackItem]) -> AlbumConsistencyReport {
    let audit_inputs: Vec<AlbumAuditTrack> = tracks
        .iter()
        .filter_map(|t| {
            let meta = t.metadata.as_ref()?;
            Some(AlbumAuditTrack {
                id: t.id.clone(),
                album: meta.album.clone(),
                album_artist: meta.album_artist.clone(),
                genre: meta.genre.clone(),
                parent_folder: Some(t.parent_folder.clone()),
            })
        })
        .collect();

    audit_album_consistency(&audit_inputs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_non_destructively_preserving_local_fields_feats_and_blocking_genre_inconnu() {
        // Cas 12 Choque.mp3 + Killah (feat. Gesaffelstein)
        let local = ExistingTrackTags {
            title: Some("Killah (feat. Gesaffelstein)".to_string()),
            artist: Some("Lady Gaga".to_string()),
            album_artist: Some("Lady Gaga".to_string()),
            album: Some("MAYHEM".to_string()),
            year: Some(2025),
            genre: Some("Pop".to_string()),
            track_number: Some(12),
            track_total: Some(14),
            disc_number: Some(1),
            disc_total: Some(1),
            bpm: Some(118),
            initial_key: Some("8A".to_string()),
            embedded_artwork_path: Some("/tmp/cover_local.jpg".to_string()),
            ..Default::default()
        };

        let incoming_deezer = TrackMetadata {
            title: "Killah".to_string(), // Deezer a omis (feat. Gesaffelstein)
            artist: "Lady Gaga".to_string(),
            album_artist: "Lady Gaga, Gesaffelstein".to_string(), // featurings parasites dans album_artist
            album: "MAYHEM".to_string(),
            track_number: None,             // vide !
            track_total: None,              // vide !
            disc_number: None,              // vide !
            disc_total: None,
            year: None,                     // vide !
            genre: Some("Genre Inconnu".to_string()), // chaîne poubelle !
            artwork_url: None,              // vide !
            is_compilation: false,
            source: Some(MetadataSource::Deezer),
            lyrics: None,
            synced_lyrics: None,
            bpm: None,
            initial_key: None,
        };

        let merged = merge_metadata_non_destructively(&local, &incoming_deezer);
        assert_eq!(merged.title, "Killah (feat. Gesaffelstein)");
        assert_eq!(merged.artist, "Lady Gaga");
        assert_eq!(merged.album_artist, "Lady Gaga");
        assert_eq!(merged.album, "MAYHEM");
        assert_eq!(merged.track_number, Some(12));
        assert_eq!(merged.track_total, Some(14));
        assert_eq!(merged.disc_number, Some(1));
        assert_eq!(merged.disc_total, Some(1));
        assert_eq!(merged.year, Some(2025));
        assert_eq!(merged.genre.as_deref(), Some("Pop"));
        assert_eq!(merged.bpm, Some(118));
        assert_eq!(merged.initial_key.as_deref(), Some("8A"));
    }

    #[test]
    fn enforces_primary_album_artist_on_multi_featuring_album_mas_cara() {
        let local = ExistingTrackTags::default();
        let incoming = TrackMetadata {
            title: "Choque (feat. Ozuna & Tokischa)".to_string(),
            artist: "Bad Gyal, Ozuna & Tokischa".to_string(),
            album_artist: "Bad Gyal, Ozuna & Tokischa".to_string(),
            album: "Ma\u{0301}s Cara".to_string(), // NFD -> doit devenir NFC
            track_number: Some(12),
            track_total: Some(15),
            disc_number: Some(1),
            disc_total: Some(1),
            year: Some(2026),
            genre: Some("Latino".to_string()),
            artwork_url: None,
            is_compilation: false,
            source: Some(MetadataSource::Deezer),
            lyrics: None,
            synced_lyrics: None,
            bpm: None,
            initial_key: None,
        };

        let merged = merge_metadata_non_destructively(&local, &incoming);
        assert_eq!(merged.album_artist, "Bad Gyal");
        assert_eq!(merged.album, "Más Cara");
        assert_eq!(merged.genre.as_deref(), Some("Latin"));
    }

    #[test]
    fn audits_album_consistency_detecting_album_artist_album_and_genre_divergences() {
        let tracks = vec![
            AlbumAuditTrack {
                id: "t1".into(),
                album: "Más Cara".into(),
                album_artist: "Bad Gyal".into(),
                genre: Some("Latin".into()),
                parent_folder: Some("Más Cara".into()),
            },
            AlbumAuditTrack {
                id: "t2".into(),
                album: "Mas Cara".into(),
                album_artist: "Bad Gyal & Ozuna".into(),
                genre: Some("Latino".into()),
                parent_folder: Some("Más Cara".into()),
            },
            AlbumAuditTrack {
                id: "t3".into(),
                album: "Más Cara".into(),
                album_artist: "Bad Gyal".into(),
                genre: Some("Latin".into()),
                parent_folder: Some("Más Cara".into()),
            },
        ];

        let report = audit_album_consistency(&tracks);
        assert!(report.has_issues);
        assert_eq!(report.total_albums_checked, 1);
        assert_eq!(report.issues.len(), 3);

        let aa_issue = report.issues.iter().find(|i| i.field == "album_artist").unwrap();
        assert_eq!(aa_issue.recommended_value, "Bad Gyal");

        let alb_issue = report.issues.iter().find(|i| i.field == "album").unwrap();
        assert_eq!(alb_issue.recommended_value, "Más Cara");

        let genre_issue = report.issues.iter().find(|i| i.field == "genre").unwrap();
        assert_eq!(genre_issue.recommended_value, "Latin");
    }

    #[test]
    fn detects_complete_local_metadata_for_keep_local_tags_shortcut() {
        let complete = ExistingTrackTags {
            title: Some("Cave Dungeon".into()),
            artist: Some("Koji Kondo".into()),
            album: Some("Super Mario 64 Original Soundtrack".into()),
            embedded_artwork_path: Some("/tmp/sm64.jpg".into()),
            ..Default::default()
        };
        assert!(has_complete_local_metadata(&complete, false));

        let missing_artwork = ExistingTrackTags {
            embedded_artwork_path: None,
            ..complete.clone()
        };
        assert!(!has_complete_local_metadata(&missing_artwork, false));
        assert!(has_complete_local_metadata(&missing_artwork, true));

        let missing_album = ExistingTrackTags {
            album: None,
            ..complete
        };
        assert!(!has_complete_local_metadata(&missing_album, true));
    }

    #[test]
    fn preserves_protected_variant_suffixes_against_studio_api_overwrite_issue_88() {
        let studio_incoming = |artist: &str, title: &str, album: &str| TrackMetadata {
            title: title.into(),
            artist: artist.into(),
            album_artist: artist.into(),
            album: album.into(),
            track_number: Some(5),
            track_total: Some(16),
            disc_number: Some(1),
            disc_total: Some(1),
            year: Some(2020),
            genre: Some("Pop".into()),
            artwork_url: None,
            is_compilation: false,
            source: Some(MetadataSource::Deezer),
            lyrics: None,
            synced_lyrics: None,
            bpm: None,
            initial_key: None,
        };

        // 1. Free Woman (Demo) ne doit jamais devenir "Free Woman"
        let local_demo = ExistingTrackTags {
            title: Some("Free Woman (Demo)".into()),
            artist: Some("Lady Gaga".into()),
            ..Default::default()
        };
        let merged_demo = merge_metadata_non_destructively(
            &local_demo,
            &studio_incoming("Lady Gaga", "Free Woman", "Chromatica"),
        );
        assert_eq!(merged_demo.title, "Free Woman (Demo)");

        // 2. Angel Down [Work Tape] ne doit jamais perdre [Work Tape]
        let local_wt = ExistingTrackTags {
            title: Some("Angel Down [Work Tape]".into()),
            artist: Some("Lady Gaga".into()),
            ..Default::default()
        };
        let merged_wt = merge_metadata_non_destructively(
            &local_wt,
            &studio_incoming("Lady Gaga", "Angel Down", "Joanne"),
        );
        assert_eq!(merged_wt.title, "Angel Down [Work Tape]");

        // 3. Pause Menu (Alternate Mix) ne doit jamais perdre (Alternate Mix)
        let local_alt = ExistingTrackTags {
            title: Some("Pause Menu (Alternate Mix)".into()),
            artist: Some("Nintendo".into()),
            ..Default::default()
        };
        let merged_alt = merge_metadata_non_destructively(
            &local_alt,
            &studio_incoming("Nintendo", "Pause Menu", "OST"),
        );
        assert_eq!(merged_alt.title, "Pause Menu (Alternate Mix)");

        // 4. Titre Unreleased hors parenthèses ou entre parenthèses préservé
        let local_unreleased = ExistingTrackTags {
            title: Some("Out Of Control (Unreleased)".into()),
            artist: Some("Lady Gaga".into()),
            ..Default::default()
        };
        let merged_unreleased = merge_metadata_non_destructively(
            &local_unreleased,
            &studio_incoming("Lady Gaga", "Out Of Control", "Single"),
        );
        assert_eq!(merged_unreleased.title, "Out Of Control (Unreleased)");
    }
}
