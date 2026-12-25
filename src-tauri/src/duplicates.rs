//! Détection intelligente de doublons dans la file audio (SPECIFICATIONS.md · Issues #14, #87, #88).
//!
//! - Score audio strictement technique : Lossless > Lossy, puis `kbps`, `kHz`, `bit_depth`
//!   (interdiction absolue de départager sur la taille brute en Mo).
//! - Gestion explicite des `EX ÆQUO` et conservation de l'ordre naturel (`PISTE B` peut gagner).
//! - Garde-fou d'écart de durée strict (`<= 15 s`).
//! - Normalisation Unicode NFC, équivalence `_` / `'` / apostrophe typographique, suffixes `__mac`,
//!   doublons inter-formats (`.m4a` vs `.mp3`) et isolation stricte des variantes protégées.

use std::collections::HashMap;
use std::path::Path;

use crate::identification::normalizer::to_nfc;
use crate::models::{AudioTrackItem, DuplicateGroup};
use crate::tagger::rules::{
    clean_filename_stem, detect_all_protected_keywords, extract_folder_hints,
    extract_primary_artist, normalize_for_match, split_artist_title, strip_duplicate_copy_suffix,
    strip_feat_from_title,
};

/// Écart maximal de durée (en secondes) autorisé entre deux pistes d'un même groupe de doublons.
pub const MAX_DUPLICATE_DURATION_DIFF_SECS: u64 = 15;

struct DuplicateSignature {
    key: String,
    display_label: String,
    match_reason: String,
}

/// Retourne `true` pour les formats audio sans perte (Lossless).
pub fn is_lossless_format(ext: &str) -> bool {
    matches!(
        ext.trim().to_ascii_uppercase().as_str(),
        "FLAC" | "WAV" | "ALAC" | "AIFF"
    )
}

/// Tuple de qualité audio pure :
/// 1. Lossless (`1`) > Lossy (`0`)
/// 2. Débit réel (`kbps`)
/// 3. Fréquence d'échantillonnage (`Hz`)
/// 4. Profondeur de bits (`bit_depth`)
///
/// Ne tient **jamais** compte de `size_bytes`.
pub fn track_audio_quality_tuple(track: &AudioTrackItem) -> (u8, u32, u32, u8) {
    (
        u8::from(is_lossless_format(&track.extension)),
        track.bitrate_kbps.unwrap_or(0),
        track.sample_rate_hz.unwrap_or(0),
        track.bit_depth.unwrap_or(0),
    )
}

fn normalize_for_duplicate_key(input: &str) -> String {
    let nfc = to_nfc(input);
    normalize_for_match(&nfc)
}

fn track_variant_signature(track: &AudioTrackItem) -> String {
    let mut variants = detect_all_protected_keywords(&to_nfc(&track.file_name));
    if let Some(meta) = &track.metadata {
        for kw in detect_all_protected_keywords(&to_nfc(&meta.title)) {
            if !variants.contains(&kw) {
                variants.push(kw);
            }
        }
    }
    variants.sort_unstable();
    if variants.is_empty() {
        "studio".to_string()
    } else {
        variants.join("+")
    }
}

fn durations_compatible(a: &AudioTrackItem, b: &AudioTrackItem) -> bool {
    match (a.duration_secs, b.duration_secs) {
        (Some(da), Some(db)) => da.abs_diff(db) <= MAX_DUPLICATE_DURATION_DIFF_SECS,
        _ => true,
    }
}

fn compute_duplicate_signature(track: &AudioTrackItem) -> Option<DuplicateSignature> {
    let variant_sig = track_variant_signature(track);

    if let Some(meta) = &track.metadata {
        let primary_artist = extract_primary_artist(&to_nfc(&meta.artist));
        let clean_title = strip_duplicate_copy_suffix(&strip_feat_from_title(&to_nfc(&meta.title)));
        let norm_artist = normalize_for_duplicate_key(&primary_artist);
        let norm_title = normalize_for_duplicate_key(&clean_title);

        if !norm_artist.is_empty() && !norm_title.is_empty() {
            return Some(DuplicateSignature {
                key: format!("at::{norm_artist}::{norm_title}::var::{variant_sig}"),
                display_label: format!("{primary_artist} — {clean_title}"),
                match_reason: "Même artiste & titre identifiés".to_string(),
            });
        }
    }

    let nfc_file_name = to_nfc(&track.file_name);
    let cleaned_stem = clean_filename_stem(&nfc_file_name);
    if cleaned_stem.is_empty() {
        return None;
    }

    if let Some((artist, title)) = split_artist_title(&cleaned_stem) {
        let primary_artist = extract_primary_artist(&artist);
        let clean_title = strip_duplicate_copy_suffix(&strip_feat_from_title(&title));
        let norm_artist = normalize_for_duplicate_key(&primary_artist);
        let norm_title = normalize_for_duplicate_key(&clean_title);

        if !norm_artist.is_empty() && !norm_title.is_empty() {
            return Some(DuplicateSignature {
                key: format!("at::{norm_artist}::{norm_title}::var::{variant_sig}"),
                display_label: format!("{primary_artist} — {clean_title}"),
                match_reason: "Nom normalisé identique (variante / copie)".to_string(),
            });
        }
    }

    // Repli multi-format : si le fichier n'a pas de séparateur "Artiste - Titre" mais réside
    // dans un dossier d'artiste non générique (ex. Kim Petras/01. Future Starts Now.m4a).
    let (folder_artist, _) = extract_folder_hints(Path::new(&track.source_path));
    if let Some(artist) = folder_artist {
        let primary_artist = extract_primary_artist(&to_nfc(&artist));
        let clean_title = strip_duplicate_copy_suffix(&strip_feat_from_title(&cleaned_stem));
        let norm_artist = normalize_for_duplicate_key(&primary_artist);
        let norm_title = normalize_for_duplicate_key(&clean_title);

        if !norm_artist.is_empty() && !norm_title.is_empty() {
            return Some(DuplicateSignature {
                key: format!("at::{norm_artist}::{norm_title}::var::{variant_sig}"),
                display_label: format!("{primary_artist} — {clean_title}"),
                match_reason: "Nom normalisé identique (variante / copie)".to_string(),
            });
        }
    }

    let norm_stem = normalize_for_duplicate_key(&cleaned_stem);
    if norm_stem.is_empty() {
        return None;
    }

    Some(DuplicateSignature {
        key: format!("stem::{norm_stem}::var::{variant_sig}"),
        display_label: cleaned_stem,
        match_reason: "Nom de fichier nettoyé identique".to_string(),
    })
}

/// Partitionne un bucket de même signature en sous-groupes dont toutes les paires respectent
/// le garde-fou d'écart de durée (`<= MAX_DUPLICATE_DURATION_DIFF_SECS`), en conservant
/// strictement l'ordre naturel d'apparition des pistes.
fn cluster_by_duration<'a>(items: Vec<&'a AudioTrackItem>) -> Vec<Vec<&'a AudioTrackItem>> {
    let mut clusters: Vec<Vec<&'a AudioTrackItem>> = Vec::new();
    for item in items {
        if let Some(cluster) = clusters
            .iter_mut()
            .find(|c| c.iter().all(|member| durations_compatible(member, item)))
        {
            cluster.push(item);
        } else {
            clusters.push(vec![item]);
        }
    }
    clusters.into_iter().filter(|c| c.len() >= 2).collect()
}

/// Détecte tous les groupes de doublons (>= 2 pistes partageant la même signature et une durée
/// compatible <= 15 s).
///
/// L'ordre naturel des pistes est préservé (sans forcer le gagnant en `PISTE A`).
/// `recommended_track_id` désigne l'unique gagnant technique, ou `None` avec `is_tie = true`
/// en cas d'égalité stricte (`EX ÆQUO`).
pub fn detect_duplicate_groups(tracks: &[AudioTrackItem]) -> Vec<DuplicateGroup> {
    struct Bucket<'a> {
        display_label: String,
        match_reason: String,
        has_metadata_match: bool,
        first_seen_idx: usize,
        items: Vec<&'a AudioTrackItem>,
    }

    let mut buckets: HashMap<String, Bucket<'_>> = HashMap::new();

    for (idx, track) in tracks.iter().enumerate() {
        let Some(sig) = compute_duplicate_signature(track) else {
            continue;
        };

        let is_meta = track.metadata.is_some();
        let entry = buckets.entry(sig.key).or_insert_with(|| Bucket {
            display_label: sig.display_label.clone(),
            match_reason: sig.match_reason.clone(),
            has_metadata_match: is_meta,
            first_seen_idx: idx,
            items: Vec::new(),
        });

        if is_meta && !entry.has_metadata_match {
            entry.display_label = sig.display_label;
            entry.match_reason = sig.match_reason;
            entry.has_metadata_match = true;
        }

        entry.items.push(track);
    }

    let mut grouped: Vec<(usize, DuplicateGroup)> = Vec::new();

    for (base_key, bucket) in buckets {
        if bucket.items.len() < 2 {
            continue;
        }

        let clusters = cluster_by_duration(bucket.items);
        let multi_clusters = clusters.len() > 1;

        for (cluster_idx, cluster) in clusters.into_iter().enumerate() {
            let best_tuple = cluster
                .iter()
                .map(|t| track_audio_quality_tuple(t))
                .max()
                .unwrap_or((0, 0, 0, 0));

            let winners: Vec<&AudioTrackItem> = cluster
                .iter()
                .copied()
                .filter(|t| track_audio_quality_tuple(t) == best_tuple)
                .collect();

            let (recommended_track_id, is_tie) = if winners.len() == 1 {
                (Some(winners[0].id.clone()), false)
            } else {
                (None, true)
            };

            let group_key = if multi_clusters {
                format!("{base_key}::c{cluster_idx}")
            } else {
                base_key.clone()
            };

            let track_ids = cluster.into_iter().map(|t| t.id.clone()).collect();

            grouped.push((
                bucket.first_seen_idx,
                DuplicateGroup {
                    group_key,
                    display_label: bucket.display_label.clone(),
                    match_reason: bucket.match_reason.clone(),
                    track_ids,
                    recommended_track_id,
                    is_tie,
                },
            ));
        }
    }

    grouped.sort_by_key(|(idx, _)| *idx);
    grouped.into_iter().map(|(_, group)| group).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{MetadataSource, TrackMetadata, TrackStatus};

    struct MockSpec<'a> {
        id: &'a str,
        file_name: &'a str,
        ext: &'a str,
        size_bytes: u64,
        bitrate_kbps: Option<u32>,
        sample_rate_hz: Option<u32>,
        bit_depth: Option<u8>,
        duration_secs: Option<u64>,
        metadata: Option<(&'a str, &'a str)>,
    }

    fn build_mock(spec: MockSpec<'_>) -> AudioTrackItem {
        AudioTrackItem {
            id: spec.id.to_string(),
            source_path: format!("/music/Imports/{}", spec.file_name),
            file_name: spec.file_name.to_string(),
            parent_folder: "Imports".to_string(),
            extension: spec.ext.to_string(),
            size_bytes: spec.size_bytes,
            has_protected_keyword: false,
            status: if spec.metadata.is_some() {
                TrackStatus::Completed
            } else {
                TrackStatus::Pending
            },
            metadata: spec.metadata.map(|(artist, title)| TrackMetadata {
                title: title.to_string(),
                artist: artist.to_string(),
                album_artist: artist.to_string(),
                album: "Album Test".to_string(),
                track_number: None,
                track_total: None,
                disc_number: None,
                disc_total: None,
                year: Some(2024),
                genre: Some("Pop".to_string()),
                artwork_url: None,
                is_compilation: false,
                source: Some(MetadataSource::AppleMusic),
                lyrics: None,
                synced_lyrics: None,
                bpm: None,
                initial_key: None,
            }),
            exported_path: None,
            local_artwork_path: None,
            embedded_artwork_path: None,
            review_reason: None,
            candidates: Vec::new(),
            last_query_used: None,
            duration_secs: spec.duration_secs,
            bitrate_kbps: spec.bitrate_kbps,
            sample_rate_hz: spec.sample_rate_hz,
            bit_depth: spec.bit_depth,
        }
    }

    fn mock_track(
        id: &str,
        file_name: &str,
        ext: &str,
        size_bytes: u64,
        bitrate_kbps: Option<u32>,
        metadata: Option<(&str, &str)>,
    ) -> AudioTrackItem {
        build_mock(MockSpec {
            id,
            file_name,
            ext,
            size_bytes,
            bitrate_kbps,
            sample_rate_hz: Some(44_100),
            bit_depth: None,
            duration_secs: Some(210),
            metadata,
        })
    }

    fn with_audio(
        mut track: AudioTrackItem,
        sample_rate_hz: Option<u32>,
        bit_depth: Option<u8>,
        duration_secs: Option<u64>,
    ) -> AudioTrackItem {
        track.sample_rate_hz = sample_rate_hz;
        track.bit_depth = bit_depth;
        track.duration_secs = duration_secs;
        track
    }

    #[test]
    fn detects_copy_suffix_variants_and_recommends_lossless_without_reordering_to_track_a() {
        // PISTE A = mp3_low, PISTE B = flac_hi, PISTE C = mp3_320
        // L'ordre naturel est préservé et PISTE B (flac_hi) porte la recommandation.
        let tracks = vec![
            mock_track(
                "mp3_low",
                "Bad Gyal - Chulo__2.mp3",
                "MP3",
                4_000_000,
                Some(128),
                None,
            ),
            mock_track(
                "flac_hi",
                "Bad Gyal - Chulo (1).flac",
                "FLAC",
                32_000_000,
                Some(1024),
                None,
            ),
            mock_track(
                "mp3_320",
                "01. Bad Gyal - Chulo_1.mp3",
                "MP3",
                9_000_000,
                Some(320),
                None,
            ),
        ];

        let groups = detect_duplicate_groups(&tracks);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].track_ids, vec!["mp3_low", "flac_hi", "mp3_320"]);
        assert_eq!(groups[0].recommended_track_id.as_deref(), Some("flac_hi"));
        assert!(!groups[0].is_tie);
    }

    #[test]
    fn audio_score_ignores_file_size_bytes_and_marks_future_starts_now_as_tie() {
        // Cas terrain #87 : Future Starts Now 14,4 Mo vs 8,9 Mo à 263 kbps · 44,1 kHz -> EX ÆQUO
        let tracks = vec![
            with_audio(
                mock_track(
                    "track_a",
                    "Kim Petras - Future Starts Now.m4a",
                    "M4A",
                    14_400_000,
                    Some(263),
                    Some(("Kim Petras", "Future Starts Now")),
                ),
                Some(44_100),
                None,
                Some(204),
            ),
            with_audio(
                mock_track(
                    "track_b",
                    "Kim Petras - Future Starts Now (1).m4a",
                    "M4A",
                    8_900_000,
                    Some(263),
                    Some(("Kim Petras", "Future Starts Now")),
                ),
                Some(44_100),
                None,
                Some(204),
            ),
        ];

        let groups = detect_duplicate_groups(&tracks);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].recommended_track_id, None);
        assert!(groups[0].is_tie, "Same technical specs must be EX ÆQUO regardless of size_bytes");
    }

    #[test]
    fn marks_two_identical_wav_1536_48khz_as_ex_aequo() {
        // Cas terrain #87 : deux WAV 1536 kbps · 48 kHz -> EX ÆQUO (ne jamais forcer PISTE A)
        let tracks = vec![
            with_audio(
                mock_track("wav_a", "Beyoncé - Don't Hurt Yourself.wav", "WAV", 45_000_000, Some(1536), None),
                Some(48_000),
                Some(16),
                Some(233),
            ),
            with_audio(
                mock_track("wav_b", "Beyoncé - Don_t Hurt Yourself__mac.wav", "WAV", 44_800_000, Some(1536), None),
                Some(48_000),
                Some(16),
                Some(233),
            ),
        ];

        let groups = detect_duplicate_groups(&tracks);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].track_ids, vec!["wav_a", "wav_b"]);
        assert_eq!(groups[0].recommended_track_id, None);
        assert!(groups[0].is_tie);
    }

    #[test]
    fn recommends_track_b_when_technically_superior_by_hierarchy() {
        // 1) Lossless > Lossy (PISTE B gagne)
        let pair_lossless = vec![
            with_audio(mock_track("a", "Artist - Song.mp3", "MP3", 15_000_000, Some(320), None), Some(48_000), None, Some(200)),
            with_audio(mock_track("b", "Artist - Song.flac", "FLAC", 10_000_000, Some(900), None), Some(44_100), Some(16), Some(200)),
        ];
        let g1 = detect_duplicate_groups(&pair_lossless);
        assert_eq!(g1[0].track_ids, vec!["a", "b"]);
        assert_eq!(g1[0].recommended_track_id.as_deref(), Some("b"));
        assert!(!g1[0].is_tie);

        // 2) kbps (PISTE B 320 kbps gagne même si PISTE A pèse plus lourd en Mo)
        let pair_kbps = vec![
            with_audio(mock_track("a", "Artist - Song.mp3", "MP3", 12_000_000, Some(192), None), Some(44_100), None, Some(200)),
            with_audio(mock_track("b", "Artist - Song (1).mp3", "MP3", 7_000_000, Some(320), None), Some(44_100), None, Some(200)),
        ];
        let g2 = detect_duplicate_groups(&pair_kbps);
        assert_eq!(g2[0].track_ids, vec!["a", "b"]);
        assert_eq!(g2[0].recommended_track_id.as_deref(), Some("b"));

        // 3) kHz à kbps égal (48 kHz > 44.1 kHz)
        let pair_khz = vec![
            with_audio(mock_track("a", "Artist - Song.wav", "WAV", 40_000_000, Some(1536), None), Some(44_100), Some(16), Some(200)),
            with_audio(mock_track("b", "Artist - Song (1).wav", "WAV", 38_000_000, Some(1536), None), Some(48_000), Some(16), Some(200)),
        ];
        let g3 = detect_duplicate_groups(&pair_khz);
        assert_eq!(g3[0].recommended_track_id.as_deref(), Some("b"));

        // 4) bit_depth à kbps et kHz égaux (24-bit > 16-bit)
        let pair_bit = vec![
            with_audio(mock_track("a", "Artist - Song.flac", "FLAC", 35_000_000, Some(1411), None), Some(48_000), Some(16), Some(200)),
            with_audio(mock_track("b", "Artist - Song (1).flac", "FLAC", 30_000_000, Some(1411), None), Some(48_000), Some(24), Some(200)),
        ];
        let g4 = detect_duplicate_groups(&pair_bit);
        assert_eq!(g4[0].recommended_track_id.as_deref(), Some("b"));
    }

    #[test]
    fn rejects_duplicate_grouping_when_duration_diff_exceeds_15_seconds() {
        // Cas terrain #87 : Free Woman 3:41 (221s) vs 6:18 (378s)
        let free_woman = vec![
            with_audio(
                mock_track("fw_short", "Lady Gaga - Free Woman.mp3", "MP3", 8_500_000, Some(320), Some(("Lady Gaga", "Free Woman"))),
                Some(44_100),
                None,
                Some(221),
            ),
            with_audio(
                mock_track("fw_long", "Lady Gaga - Free Woman (1).mp3", "MP3", 14_500_000, Some(320), Some(("Lady Gaga", "Free Woman"))),
                Some(44_100),
                None,
                Some(378),
            ),
        ];
        assert!(
            detect_duplicate_groups(&free_woman).is_empty(),
            "Free Woman 3:41 vs 6:18 must NOT be grouped"
        );

        // Cas terrain #87 : Choque 3:19 (199s) vs 2:35 (155s) -> écart 44s > 15s
        let choque = vec![
            with_audio(
                mock_track("choque_a", "Bad Gyal - Choque.mp3", "MP3", 4_700_000, Some(192), Some(("Bad Gyal", "Choque"))),
                Some(44_100),
                None,
                Some(199),
            ),
            with_audio(
                mock_track("choque_b", "Bad Gyal - Choque (1).mp3", "MP3", 3_700_000, Some(192), Some(("Bad Gyal", "Choque"))),
                Some(44_100),
                None,
                Some(155),
            ),
        ];
        assert!(detect_duplicate_groups(&choque).is_empty());

        // Borne exacte : 15s -> accepté ; 16s -> rejeté
        let at_15 = vec![
            with_audio(mock_track("t1", "A - B.mp3", "MP3", 5_000_000, Some(320), None), Some(44_100), None, Some(200)),
            with_audio(mock_track("t2", "A - B (1).mp3", "MP3", 5_000_000, Some(320), None), Some(44_100), None, Some(215)),
        ];
        assert_eq!(detect_duplicate_groups(&at_15).len(), 1);

        let at_16 = vec![
            with_audio(mock_track("t1", "A - B.mp3", "MP3", 5_000_000, Some(320), None), Some(44_100), None, Some(200)),
            with_audio(mock_track("t2", "A - B (1).mp3", "MP3", 5_000_000, Some(320), None), Some(44_100), None, Some(216)),
        ];
        assert!(detect_duplicate_groups(&at_16).is_empty());
    }

    #[test]
    fn catches_missed_duplicates_underscore_apostrophe_nfc_mac_suffix_and_m4a_vs_mp3() {
        // 1. NFD vs NFC + `_` vs `'` vs apostrophe typographique `’` + `__mac` (WAV Beyoncé)
        let beyonce_tracks = vec![
            with_audio(
                mock_track("bey_nfd_underscore", "Beyonce\u{0301} - Don_t Hurt Yourself__mac.wav", "WAV", 42_000_000, Some(1536), None),
                Some(48_000),
                Some(16),
                Some(233),
            ),
            with_audio(
                mock_track("bey_nfc_typo_apo", "Beyoncé - Don\u{2019}t Hurt Yourself.wav", "WAV", 42_100_000, Some(1536), None),
                Some(48_000),
                Some(16),
                Some(234),
            ),
        ];
        let g_bey = detect_duplicate_groups(&beyonce_tracks);
        assert_eq!(g_bey.len(), 1);
        assert_eq!(g_bey[0].track_ids, vec!["bey_nfd_underscore", "bey_nfc_typo_apo"]);
        assert!(g_bey[0].is_tie);

        // 2. Multi-format .m4a vs .mp3 avec mêmes Artist + Title normalisés et durée proche <= 15s (Kim Petras)
        let kim_tracks = vec![
            with_audio(
                mock_track("kim_m4a", "01 Future Starts Now.m4a", "M4A", 8_900_000, Some(256), Some(("Kim Petras", "Future Starts Now"))),
                Some(44_100),
                None,
                Some(204),
            ),
            with_audio(
                mock_track("kim_mp3", "Kim Petras - Future Starts Now.mp3", "MP3", 9_200_000, Some(320), Some(("Kim Petras", "Future Starts Now"))),
                Some(44_100),
                None,
                Some(206),
            ),
        ];
        let g_kim = detect_duplicate_groups(&kim_tracks);
        assert_eq!(g_kim.len(), 1);
        assert_eq!(g_kim[0].track_ids, vec!["kim_m4a", "kim_mp3"]);
        assert_eq!(g_kim[0].recommended_track_id.as_deref(), Some("kim_mp3"));
    }

    #[test]
    fn detects_duplicates_across_identified_and_pending_tracks_ignoring_feat_and_accents() {
        let tracks = vec![
            mock_track(
                "identified",
                "random_download_001.mp3",
                "MP3",
                8_200_000,
                Some(320),
                Some(("Beyoncé", "Drunk in Love (feat. JAY-Z)")),
            ),
            mock_track(
                "pending_copy",
                "Beyonce - Drunk in Love (1).m4a",
                "M4A",
                9_500_000,
                Some(256),
                None,
            ),
        ];

        let groups = detect_duplicate_groups(&tracks);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].track_ids.len(), 2);
        assert_eq!(groups[0].display_label, "Beyoncé — Drunk in Love");
        assert_eq!(groups[0].recommended_track_id.as_deref(), Some("identified"));
    }

    #[test]
    fn does_not_merge_distinct_protected_variants_as_strict_duplicates() {
        let tracks = vec![
            mock_track(
                "studio",
                "Lady Gaga - Free Woman.mp3",
                "MP3",
                9_000_000,
                Some(320),
                Some(("Lady Gaga", "Free Woman")),
            ),
            mock_track(
                "demo",
                "Lady Gaga - Free Woman (Demo).mp3",
                "MP3",
                9_100_000,
                Some(320),
                Some(("Lady Gaga", "Free Woman (Demo)")),
            ),
            mock_track(
                "live",
                "Lady Gaga - Free Woman (Live).mp3",
                "MP3",
                9_200_000,
                Some(320),
                None,
            ),
            mock_track(
                "instrumental",
                "Lady Gaga - Free Woman [Instrumental].mp3",
                "MP3",
                9_300_000,
                Some(320),
                None,
            ),
            mock_track(
                "remix",
                "Lady Gaga - Free Woman (Remix).mp3",
                "MP3",
                9_400_000,
                Some(320),
                Some(("Lady Gaga", "Free Woman (Remix)")),
            ),
        ];

        let groups = detect_duplicate_groups(&tracks);
        assert!(
            groups.is_empty(),
            "Studio, Demo, Live, Instrumental, and Remix versions must remain distinct"
        );
    }
}
