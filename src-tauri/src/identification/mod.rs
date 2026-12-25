//! Architecture modulaire d'identification, scoring, fusion non destructive et cohérence export
//! pour TagCrate `v0.6.2` (Lot 1 — Issues `#84`, `#85`, `#86`).
//!
//! 4 modules découplés et testables indépendamment :
//! 1. [`normalizer`] : Normalisation Unicode NFC, nettoyage déterministe, séparation Artiste principal vs Featurings.
//! 2. [`providers`] : Pipeline en cascade via trait unifié (`Deezer #1` + `/track/{id}` → `Apple Music #2` → `MusicBrainz` / `Discogs` → `YouTube` / `SoundCloud` filtrés).
//! 3. [`scoring`] : Moteur d'arbitrage pur déterministe (seuil dur, `Album > Single` sans dédup croisée, malus compil/DJ Mix/reprises, `Part I ≠ Pt. 2`, garde-fou live).
//! 4. [`merge`] : Fusion non destructive (zéro écrasement / zéro `"Genre Inconnu"`), anti-fragmentation iOS (`Album Artist` primaire + audit pré-export par album).

pub mod merge;
pub mod normalizer;
pub mod providers;
pub mod scoring;

#[cfg(test)]
mod integration_tests {
    use std::path::{Path, PathBuf};

    use crate::api::deezer::{
        DeezerAlbumDetail, DeezerArtist, DeezerGenre, DeezerGenresEnvelope, apply_album_detail,
        apply_track_detail, parse_deezer_search_items, parse_deezer_track_detail_json,
    };
    use crate::identification::merge::{
        AlbumAuditTrack, audit_album_consistency, build_metadata_from_local_tags,
        merge_metadata_non_destructively,
    };
    use crate::identification::normalizer::{
        build_local_album_contexts, build_normalized_query, to_nfc,
    };
    use crate::identification::providers::candidate_to_track_metadata;
    use crate::identification::scoring::arbitrate_candidates;
    use crate::models::{ExistingTrackTags, MetadataSource, ReleaseType, TrackCandidate};

    #[test]
    fn protects_all_13_live_tracks_of_the_chromatica_ball_from_studio_scattering() {
        // Reproduit fidèlement le constat terrain #85 :
        // 13 pistes live d'un même dossier/album (6:18 à 8:03) sans mot-clé "(Live)" dans le titre.
        let track_specs: Vec<(String, PathBuf, ExistingTrackTags)> = [
            ("01 Bad Romance.mp3", "Bad Romance", 378),
            ("02 Alice.mp3", "Alice", 392),
            ("03 Replay.mp3", "Replay", 405),
            ("04 Monster.mp3", "Monster", 412),
            ("05 911.mp3", "911", 398),
            ("06 Sour Candy.mp3", "Sour Candy", 420),
            ("07 Telephone.mp3", "Telephone", 435),
            ("08 LoveGame.mp3", "LoveGame", 441),
            ("09 Babylon.mp3", "Babylon", 410),
            ("10 Free Woman.mp3", "Free Woman", 425),
            ("11 Born This Way.mp3", "Born This Way", 460),
            ("12 Stupid Love.mp3", "Stupid Love", 455),
            ("13 Rain On Me.mp3", "Rain On Me", 483),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (file, title, dur))| {
            let id = format!("live_{i}");
            let path = PathBuf::from(format!("/Music/Lady Gaga/The Chromatica Ball/{file}"));
            let tags = ExistingTrackTags {
                title: Some(title.to_string()),
                artist: Some("Lady Gaga".to_string()),
                album_artist: Some("Lady Gaga".to_string()),
                album: Some("The Chromatica Ball".to_string()),
                track_number: Some((i + 1) as u32),
                track_total: Some(13),
                duration_secs: Some(dur),
                ..Default::default()
            };
            (id, path, tags)
        })
        .collect();

        let contexts = build_local_album_contexts(
            track_specs
                .iter()
                .map(|(id, path, tags)| (id.as_str(), path.as_path(), tags)),
        );
        assert_eq!(contexts.len(), 13);

        for (id, path, tags) in &track_specs {
            let ctx = contexts.get(id).cloned().expect("context expected");
            assert!(ctx.is_live_album, "The Chromatica Ball must be marked live");
            assert_eq!(ctx.track_count_in_group, 13);

            let query = build_normalized_query(path, tags, Some(ctx));
            let studio_candidate = TrackCandidate {
                title: tags.title.clone().unwrap(),
                artist: "Lady Gaga".to_string(),
                album_artist: "Lady Gaga".to_string(),
                album: "Chromatica".to_string(),
                track_number: Some(1),
                track_total: Some(16),
                disc_number: Some(1),
                disc_total: Some(1),
                year: Some(2020),
                genre: Some("Pop".to_string()),
                artwork_url: Some("https://cdn.example.com/1000x1000.jpg".to_string()),
                is_compilation: false,
                storefront: "Deezer".to_string(),
                confidence_score: 0.95,
                source: Some(MetadataSource::Deezer),
                platform: Some("Deezer".to_string()),
                duration_secs: Some(210),
                bpm: None,
                release_type: Some(ReleaseType::Album),
                album_id: None,
            };

            let arb = arbitrate_candidates(&query, vec![studio_candidate], 6);
            assert!(
                arb.auto_match.is_none(),
                "live track {} must NOT be matched to studio album",
                tags.title.as_deref().unwrap_or("")
            );
            assert!(arb.ranked_candidates.is_empty());
            assert!(arb.blocked_by_live_guard);
        }
    }

    #[test]
    fn full_deezer_enrichment_plus_non_destructive_merge_preserves_local_tags_and_feats() {
        // Cas terrain : 12 Choque.mp3 + préservation feat. (The Lady Is A Tramp) + zéro "Genre Inconnu"
        let search_json = r#"{
            "data": [
                {
                    "id": 998877,
                    "title": "The Lady Is A Tramp",
                    "duration": 198,
                    "artist": { "name": "Tony Bennett" },
                    "album": {
                        "id": 554433,
                        "title": "Duets II",
                        "cover_big": "https://cdn-images.dzcdn.net/images/cover/xyz/500x500.jpg"
                    }
                }
            ]
        }"#;
        let track_detail_json = r#"{
            "id": 998877,
            "title": "The Lady Is A Tramp",
            "duration": 198,
            "track_position": 1,
            "disk_number": 1,
            "release_date": "2011-09-20",
            "album": {
                "id": 554433,
                "title": "Duets II",
                "cover_xl": "https://cdn-images.dzcdn.net/images/cover/xyz/1000x1000.jpg",
                "record_type": "album",
                "artist": { "name": "Tony Bennett & Lady Gaga" }
            }
        }"#;

        let mut items =
            parse_deezer_search_items(search_json, "Tony Bennett The Lady Is A Tramp").unwrap();
        let detail = parse_deezer_track_detail_json(track_detail_json).unwrap();
        apply_track_detail(&mut items[0].candidate, detail);
        apply_album_detail(
            &mut items[0].candidate,
            DeezerAlbumDetail {
                release_date: Some("2011-09-20".into()),
                nb_tracks: Some(17),
                record_type: Some("album".into()),
                cover_xl: Some("https://cdn-images.dzcdn.net/images/cover/xyz/1000x1000.jpg".into()),
                cover_big: None,
                artist: Some(DeezerArtist {
                    name: Some("Tony Bennett & Lady Gaga".into()),
                }),
                genres: Some(DeezerGenresEnvelope {
                    data: vec![DeezerGenre {
                        name: Some("Genre Inconnu".into()), // doit être ignoré !
                    }],
                }),
            },
            "Tony Bennett The Lady Is A Tramp",
        );

        let local = ExistingTrackTags {
            title: Some("The Lady Is A Tramp (feat. Lady Gaga)".into()),
            artist: Some("Tony Bennett".into()),
            genre: Some("Jazz".into()),
            track_number: Some(1),
            disc_number: Some(1),
            duration_secs: Some(198),
            ..Default::default()
        };

        let merged = merge_metadata_non_destructively(
            &local,
            &candidate_to_track_metadata(&items[0].candidate),
        );
        assert_eq!(merged.title, "The Lady Is A Tramp (feat. Lady Gaga)");
        assert_eq!(merged.album_artist, "Tony Bennett");
        assert_eq!(merged.track_number, Some(1));
        assert_eq!(merged.track_total, Some(17));
        assert_eq!(merged.disc_number, Some(1));
        assert_eq!(merged.genre.as_deref(), Some("Jazz"));
        assert!(merged.artwork_url.as_deref().unwrap().contains("1000x1000"));
    }

    #[test]
    fn preserves_local_tags_cleanly_for_complete_ost_track_and_audits_mas_cara_album() {
        let local_mario = ExistingTrackTags {
            title: Some("Cave Dungeon".into()),
            artist: Some("Koji Kondo".into()),
            album_artist: Some("Koji Kondo".into()),
            album: Some("Super Mario 64 Original Soundtrack".into()),
            track_number: Some(15),
            track_total: Some(36),
            disc_number: Some(1),
            year: Some(1996),
            genre: Some("Genre Inconnu".into()), // ne doit jamais ressortir !
            embedded_artwork_path: Some("/tmp/sm64.jpg".into()),
            ..Default::default()
        };

        let built = build_metadata_from_local_tags(&local_mario, "1-45. Cave Dungeon.mp3");
        assert_eq!(built.title, "Cave Dungeon");
        assert_eq!(built.artist, "Koji Kondo");
        assert_eq!(built.album_artist, "Koji Kondo");
        assert_eq!(built.album, "Super Mario 64 Original Soundtrack");
        assert_eq!(built.track_number, Some(15));
        assert_eq!(built.genre, None);

        // Vérification NFC bout-en-bout sur Más Cara + audit pré-export
        let q = build_normalized_query(
            Path::new("/Music/Bad Gyal/Ma\u{0301}s Cara/12 Choque.mp3"),
            &ExistingTrackTags {
                artist: Some("Bad Gyal".into()),
                album: Some("Ma\u{0301}s Cara".into()),
                ..Default::default()
            },
            None,
        );
        assert_eq!(q.album_hint.as_deref(), Some("Más Cara"));
        assert_eq!(q.api_query, to_nfc("Bad Gyal Choque"));

        let audit = audit_album_consistency(&[
            AlbumAuditTrack {
                id: "1".into(),
                album: "Más Cara".into(),
                album_artist: "Bad Gyal".into(),
                genre: Some("Latin".into()),
                parent_folder: None,
            },
            AlbumAuditTrack {
                id: "2".into(),
                album: "Más Cara".into(),
                album_artist: "Bad Gyal feat. Tokischa".into(),
                genre: Some("Latino".into()),
                parent_folder: None,
            },
        ]);
        assert!(audit.has_issues);
        assert_eq!(audit.issues.len(), 2); // album_artist + genre
    }
}
