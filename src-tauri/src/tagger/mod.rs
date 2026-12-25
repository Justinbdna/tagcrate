//! Moteur de lecture, nettoyage intégral ("Table Rase") et écriture des tags audio
//! via `lofty` (SPECIFICATIONS.md §4.1 & §4.3).
//!
//! Règle de sécurité (§5.1) : `write_clean_tags` ne doit être appelé que sur les copies
//! exportées dans `Documents/TagCrate_Export`, jamais sur les fichiers originaux.

pub mod rules;
pub mod sanitizer;

use std::borrow::Cow;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static THUMB_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

use lofty::TextEncoding;
use lofty::config::{ParseOptions, WriteOptions};
use lofty::id3::v2::{
    BinaryFrame, ExtendedTextFrame, Frame, FrameId, Id3v2Tag, SyncTextContentType,
    SynchronizedTextFrame, TimestampFormat,
};
use lofty::mp4::{Atom, AtomData, AtomIdent, Ilst};
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::prelude::*;
use lofty::probe::Probe;
use lofty::tag::{Tag, TagType};

use crate::api::apple_music::DownloadedArtwork;
use crate::api::genius::{parse_lrc_lines, strip_lrc_timestamps};
use crate::ffmpeg::ReplayGainValues;
use crate::identification::normalizer::{clean_genre, to_nfc};
use crate::models::{ExistingTrackTags, HardwareProfile, TrackMetadata};
use crate::tagger::rules::looks_like_dirty_tag;

fn non_blank(value: Option<String>) -> Option<String> {
    value.and_then(|raw| {
        let nfc = to_nfc(&raw);
        let trimmed = nfc.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

fn fnv1a_64(data: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &byte in data {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

pub const EMBEDDED_ARTWORK_CACHE_DIR_NAME: &str = "tagcrate-thumbs";
const LEGACY_EMBEDDED_ARTWORK_CACHE_DIR_NAME: &str = "tagcrate_embedded_covers";

/// Retourne le sous-dossier temporaire dédié aux miniatures de pochettes embarquées.
pub fn embedded_artwork_cache_dir() -> PathBuf {
    std::env::temp_dir().join(EMBEDDED_ARTWORK_CACHE_DIR_NAME)
}

/// Purge l'intégralité des miniatures stockées dans le dossier donné.
pub fn clear_embedded_artwork_cache_in(dir: &Path) -> Result<usize, String> {
    if !dir.is_dir() {
        return Ok(0);
    }

    let entries = std::fs::read_dir(dir).map_err(|err| {
        format!(
            "Impossible de lire le cache de miniatures {} : {err}",
            dir.display()
        )
    })?;

    let mut removed = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() && std::fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }

    Ok(removed)
}

/// Purge toutes les miniatures temporaires du cache (y compris l'ancien dossier legacy si présent).
pub fn clear_embedded_artwork_cache() -> Result<usize, String> {
    let dir = embedded_artwork_cache_dir();
    let removed = clear_embedded_artwork_cache_in(&dir)?;

    let legacy_dir = std::env::temp_dir().join(LEGACY_EMBEDDED_ARTWORK_CACHE_DIR_NAME);
    if legacy_dir.is_dir() {
        let _ = std::fs::remove_dir_all(&legacy_dir);
    }

    Ok(removed)
}

/// Supprime une miniature ciblée uniquement si elle se trouve bien dans `dir`
/// (protection contre toute suppression hors du cache temporaire).
pub fn remove_embedded_artwork_file_in(dir: &Path, raw_path: &str) -> bool {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() || !dir.is_dir() {
        return false;
    }

    let target = PathBuf::from(trimmed);
    if !target.is_file() {
        return false;
    }

    let Ok(canon_dir) = std::fs::canonicalize(dir) else {
        return false;
    };
    let Ok(canon_target) = std::fs::canonicalize(&target) else {
        return false;
    };

    if !canon_target.starts_with(&canon_dir) {
        return false;
    }

    std::fs::remove_file(&canon_target).is_ok()
}

/// Supprime les miniatures temporaires associées aux pistes retirées de la file.
pub fn remove_embedded_artwork_files(paths: &[String]) -> usize {
    let dir = embedded_artwork_cache_dir();
    paths
        .iter()
        .filter(|p| remove_embedded_artwork_file_in(&dir, p))
        .count()
}

/// Supprime les miniatures orphelines dans `dir` qui ne sont référencées par aucune piste active.
pub fn cleanup_orphan_embedded_artworks_in(dir: &Path, active_paths: &HashSet<PathBuf>) -> usize {
    if !dir.is_dir() {
        return 0;
    }

    let active_canonical: HashSet<PathBuf> = active_paths
        .iter()
        .filter_map(|p| std::fs::canonicalize(p).ok())
        .collect();

    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };

    let mut removed = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let is_active = std::fs::canonicalize(&path)
            .ok()
            .is_some_and(|canon| active_canonical.contains(&canon));
        if !is_active && std::fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }

    removed
}

/// Nettoie au démarrage les miniatures orphelines en préservant celles d'une session active.
pub fn cleanup_orphan_embedded_artworks(active_paths: &HashSet<PathBuf>) -> usize {
    let dir = embedded_artwork_cache_dir();
    let removed = cleanup_orphan_embedded_artworks_in(&dir, active_paths);

    let legacy_dir = std::env::temp_dir().join(LEGACY_EMBEDDED_ARTWORK_CACHE_DIR_NAME);
    if legacy_dir.is_dir() {
        let _ = std::fs::remove_dir_all(&legacy_dir);
    }

    removed
}

fn extract_embedded_artwork_to_temp(source_path: &Path, picture: &Picture) -> Option<String> {
    let data = picture.data();
    if data.is_empty() {
        return None;
    }

    let size_bytes = std::fs::metadata(source_path)
        .ok()
        .map(|m| m.len())
        .unwrap_or(0);
    let mut key_buf = source_path.to_string_lossy().as_bytes().to_vec();
    key_buf.extend_from_slice(&size_bytes.to_le_bytes());
    let hash = fnv1a_64(&key_buf);

    let ext = match picture.mime_type() {
        Some(MimeType::Png) => "png",
        Some(MimeType::Unknown(m)) if m.to_ascii_lowercase().contains("webp") => "webp",
        _ => "jpg",
    };

    let cache_dir = embedded_artwork_cache_dir();
    std::fs::create_dir_all(&cache_dir).ok()?;
    let dest_path = cache_dir.join(format!("cover_{hash:016x}.{ext}"));

    if !dest_path.is_file() {
        let seq = THUMB_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_path = cache_dir.join(format!(
            ".cover_{hash:016x}_{}_{seq}.{ext}.tmp",
            std::process::id()
        ));
        if std::fs::write(&tmp_path, data).is_ok() {
            if std::fs::rename(&tmp_path, &dest_path).is_err() {
                let _ = std::fs::remove_file(&tmp_path);
                if !dest_path.is_file() {
                    let _ = std::fs::write(&dest_path, data);
                }
            }
        } else {
            return None;
        }
    }

    Some(dest_path.to_string_lossy().into_owned())
}

/// Extraction rapide en lecture seule de la pochette intégrée d'un fichier audio
/// (ignore le décodage des frames audio via `read_properties(false)` pour rester fluide sur 3 000+ pistes).
pub fn extract_embedded_artwork_fast(path: &Path) -> Option<String> {
    let tagged_file = Probe::open(path)
        .ok()?
        .options(ParseOptions::new().read_properties(false))
        .guess_file_type()
        .ok()?
        .read()
        .ok()?;

    let primary = tagged_file.primary_tag().or_else(|| tagged_file.first_tag());
    for tag in primary.into_iter().chain(tagged_file.tags().iter()) {
        if let Some(pic) = tag
            .pictures()
            .iter()
            .find(|p| p.pic_type() == PictureType::CoverFront && !p.data().is_empty())
            .or_else(|| tag.pictures().iter().find(|p| !p.data().is_empty()))
        {
            return extract_embedded_artwork_to_temp(path, pic);
        }
    }

    None
}

/// Extrait en mémoire la pochette embarquée d'un fichier audio source afin de la préserver
/// lors d'un export Table Rase lorsqu'aucune pochette distante ou locale n'a été sélectionnée.
pub fn extract_embedded_artwork_downloaded(path: &Path) -> Option<DownloadedArtwork> {
    let tagged_file = Probe::open(path)
        .ok()?
        .options(ParseOptions::new().read_properties(false))
        .guess_file_type()
        .ok()?
        .read()
        .ok()?;

    let primary = tagged_file.primary_tag().or_else(|| tagged_file.first_tag());
    for tag in primary.into_iter().chain(tagged_file.tags().iter()) {
        if let Some(pic) = tag
            .pictures()
            .iter()
            .find(|p| p.pic_type() == PictureType::CoverFront && !p.data().is_empty())
            .or_else(|| tag.pictures().iter().find(|p| !p.data().is_empty()))
        {
            let mime_type = match pic.mime_type() {
                Some(MimeType::Png) => "image/png".to_string(),
                Some(MimeType::Unknown(m)) if m.to_ascii_lowercase().contains("webp") => {
                    "image/webp".to_string()
                }
                _ => "image/jpeg".to_string(),
            };
            return Some(DownloadedArtwork {
                bytes: pic.data().to_vec(),
                mime_type,
            });
        }
    }

    None
}

/// Lecture seule des tags existants sur un fichier source (ne modifie jamais le fichier).
pub fn read_existing_tags(path: &Path) -> Result<ExistingTrackTags, String> {
    let tagged_file = Probe::open(path)
        .map_err(|err| format!("Impossible d'ouvrir {} : {err}", path.display()))?
        .guess_file_type()
        .map_err(|err| format!("Format audio non reconnu pour {} : {err}", path.display()))?
        .read()
        .map_err(|err| format!("Impossible de lire les tags de {} : {err}", path.display()))?;

    let all_tags = tagged_file.tags();
    let tag_count = all_tags.len();

    let mut has_dirty_tags = false;
    for tag in all_tags {
        for item in tag.items() {
            if let Some(text) = item.value().text()
                && looks_like_dirty_tag(text)
            {
                has_dirty_tags = true;
                break;
            }
        }
        if has_dirty_tags {
            break;
        }
    }

    let primary = tagged_file.primary_tag().or_else(|| tagged_file.first_tag());
    let mut title = None;
    let mut artist = None;
    let mut album_artist = None;
    let mut album = None;
    let mut year: Option<u32> = None;
    let mut genre: Option<String> = None;
    let mut track_number: Option<u32> = None;
    let mut track_total: Option<u32> = None;
    let mut disc_number: Option<u32> = None;
    let mut disc_total: Option<u32> = None;
    let mut is_compilation: Option<bool> = None;
    let mut lyrics: Option<String> = None;
    let mut synced_lyrics: Option<String> = None;
    let mut bpm: Option<u16> = None;
    let mut initial_key: Option<String> = None;
    let mut embedded_picture: Option<&Picture> = None;

    for tag in primary.into_iter().chain(all_tags.iter()) {
        if title.is_none() {
            title = non_blank(tag.title().map(|s| s.into_owned()));
        }
        if artist.is_none() {
            artist = non_blank(tag.artist().map(|s| s.into_owned()));
        }
        if album_artist.is_none() {
            album_artist = non_blank(tag.get_string(ItemKey::AlbumArtist).map(str::to_string));
        }
        if album.is_none() {
            album = non_blank(tag.album().map(|s| s.into_owned()));
        }
        if year.is_none() {
            year = tag
                .date()
                .map(|d| u32::from(d.year))
                .or_else(|| {
                    tag.get_string(ItemKey::Year)
                        .or_else(|| tag.get_string(ItemKey::RecordingDate))
                        .or_else(|| tag.get_string(ItemKey::ReleaseDate))
                        .and_then(|raw| raw.trim().get(0..4))
                        .and_then(|y| y.parse::<u32>().ok())
                })
                .filter(|&y| (1900..=2100).contains(&y));
        }
        if genre.is_none() {
            genre = non_blank(tag.genre().map(|s| s.into_owned()))
                .and_then(|raw| clean_genre(Some(&raw)));
        }
        if track_number.is_none() {
            track_number = tag.track().filter(|&n| n > 0);
        }
        if track_total.is_none() {
            track_total = tag.track_total().filter(|&n| n > 0);
        }
        if disc_number.is_none() {
            disc_number = tag.disk().filter(|&n| n > 0);
        }
        if disc_total.is_none() {
            disc_total = tag.disk_total().filter(|&n| n > 0);
        }
        if is_compilation.is_none()
            && let Some(flag) = tag.get_string(ItemKey::FlagCompilation)
        {
            let trimmed = flag.trim();
            if trimmed == "1" || trimmed.eq_ignore_ascii_case("true") {
                is_compilation = Some(true);
            }
        }
        if lyrics.is_none() {
            let candidate_lyrics = non_blank(
                tag.get_string(ItemKey::UnsyncLyrics)
                    .or_else(|| tag.get_string(ItemKey::Lyrics))
                    .map(str::to_string),
            );
            if let Some(raw_lyrics) = candidate_lyrics {
                if synced_lyrics.is_none() && !parse_lrc_lines(&raw_lyrics).is_empty() {
                    synced_lyrics = Some(raw_lyrics.clone());
                    let plain = strip_lrc_timestamps(&raw_lyrics);
                    lyrics = if plain.is_empty() {
                        Some(raw_lyrics)
                    } else {
                        Some(plain)
                    };
                } else {
                    lyrics = Some(raw_lyrics);
                }
            }
        }
        if bpm.is_none() {
            bpm = tag
                .get_string(ItemKey::Bpm)
                .or_else(|| tag.get_string(ItemKey::IntegerBpm))
                .and_then(|raw| raw.trim().parse::<f32>().ok())
                .map(|v| v.round() as i32)
                .filter(|&v| (20..=300).contains(&v))
                .map(|v| v as u16);
        }
        if initial_key.is_none() {
            initial_key = non_blank(tag.get_string(ItemKey::InitialKey).map(str::to_string));
        }
        if embedded_picture.is_none() {
            embedded_picture = tag
                .pictures()
                .iter()
                .find(|p| p.pic_type() == PictureType::CoverFront && !p.data().is_empty())
                .or_else(|| tag.pictures().iter().find(|p| !p.data().is_empty()));
        }
        if title.is_some()
            && artist.is_some()
            && album_artist.is_some()
            && album.is_some()
            && year.is_some()
            && genre.is_some()
            && track_number.is_some()
            && disc_number.is_some()
            && lyrics.is_some()
            && bpm.is_some()
            && initial_key.is_some()
            && embedded_picture.is_some()
        {
            break;
        }
    }

    if (bpm.is_none() || initial_key.is_none())
        && tagged_file.file_type() == lofty::file::FileType::Mp4
        && let Ok(mut file) = std::fs::File::open(path)
        && let Ok(mp4) = lofty::mp4::Mp4File::read_from(
            &mut file,
            ParseOptions::new().read_properties(false),
        )
        && let Some(ilst) = mp4.ilst()
    {
        if bpm.is_none()
            && let Some(atom) = ilst.get(&AtomIdent::Fourcc(*b"tmpo"))
        {
            bpm = atom.data().find_map(|d| match d {
                AtomData::SignedInteger(v) if (20..=300).contains(v) => Some(*v as u16),
                AtomData::UnsignedInteger(v) if (20..=300).contains(v) => Some(*v as u16),
                _ => None,
            });
        }
        if initial_key.is_none()
            && let Some(atom) = ilst
                .get(&AtomIdent::Freeform {
                    mean: Cow::Borrowed("com.apple.iTunes"),
                    name: Cow::Borrowed("initialkey"),
                })
                .or_else(|| {
                    ilst.get(&AtomIdent::Freeform {
                        mean: Cow::Borrowed("com.apple.iTunes"),
                        name: Cow::Borrowed("INITIALKEY"),
                    })
                })
        {
            initial_key = atom.data().find_map(|d| match d {
                AtomData::UTF8(s) => non_blank(Some(s.clone())),
                _ => None,
            });
        }
    }

    let embedded_artwork_path =
        embedded_picture.and_then(|pic| extract_embedded_artwork_to_temp(path, pic));

    let duration_secs = {
        let secs = tagged_file.properties().duration().as_secs();
        if secs > 0 {
            Some(secs)
        } else {
            crate::ffmpeg::probe_audio_duration_secs(path)
        }
    };

    Ok(ExistingTrackTags {
        title,
        artist,
        album_artist,
        album,
        year,
        genre,
        track_number,
        track_total,
        disc_number,
        disc_total,
        is_compilation,
        lyrics,
        synced_lyrics,
        tag_count,
        has_dirty_tags,
        embedded_artwork_path,
        bpm,
        initial_key,
        duration_secs,
    })
}

/// Phase 1 (« Table Rase ») : supprime intégralement tous les conteneurs de tags présents
/// (ID3v1, ID3v2, APEv2, MP4, Vorbis, RIFF…) afin d'éradiquer commentaires publicitaires
/// et encodeurs parasites (`www.mediahuman.com`, `free-mp3`, etc.).
pub fn wipe_all_tags(target_path: &Path) -> Result<TagType, String> {
    let tagged_file = Probe::open(target_path)
        .map_err(|err| format!("Impossible d'ouvrir {} : {err}", target_path.display()))?
        .guess_file_type()
        .map_err(|err| format!("Type de fichier inconnu pour {} : {err}", target_path.display()))?
        .read()
        .map_err(|err| format!("Lecture impossible pour {} : {err}", target_path.display()))?;

    let primary_type = tagged_file.primary_tag_type();
    let existing_types: Vec<TagType> = tagged_file.tags().iter().map(|t| t.tag_type()).collect();
    drop(tagged_file);

    let write_opts = WriteOptions::default();
    for tag_type in existing_types {
        tag_type
            .remove_from_path(target_path, write_opts)
            .map_err(|err| {
                format!(
                    "Impossible de supprimer l'ancien tag {:?} de {} : {err}",
                    tag_type,
                    target_path.display()
                )
            })?;
    }

    Ok(primary_type)
}

/// Phase 2 : exécute la Table Rase puis écrit un conteneur de tags neuf et normalisé
/// conforme à `SPECIFICATIONS.md` §4.3 (+ pochette HD binaire si disponible).
pub fn write_clean_tags(
    target_path: &Path,
    metadata: &TrackMetadata,
    artwork: Option<&DownloadedArtwork>,
) -> Result<(), String> {
    write_clean_tags_for_profile(target_path, metadata, artwork, &HardwareProfile::Standard)
}

/// Phase 2 avec prise en charge du profil matériel (`Standard` = ID3v2.4 + SYLT/USLT,
/// `iPod` = ID3v2.3 + USLT, `PSP` = ID3v2.3 strict sans SYLT/USLT).
pub fn write_clean_tags_for_profile(
    target_path: &Path,
    metadata: &TrackMetadata,
    artwork: Option<&DownloadedArtwork>,
    profile: &HardwareProfile,
) -> Result<(), String> {
    write_clean_tags_for_profile_with_replaygain(target_path, metadata, artwork, profile, None)
}

/// Phase 2 complète : Table Rase + tags propres selon profil matériel + tags ReplayGain optionnels
/// (`TXXX` en ID3v2 MP3, atomes freeform `com.apple.iTunes` en MP4/M4A, Vorbis Comments en FLAC).
pub fn write_clean_tags_for_profile_with_replaygain(
    target_path: &Path,
    metadata: &TrackMetadata,
    artwork: Option<&DownloadedArtwork>,
    profile: &HardwareProfile,
    replaygain: Option<&ReplayGainValues>,
) -> Result<(), String> {
    let primary_type = wipe_all_tags(target_path)?;
    let mut tag = Tag::new(primary_type);
    let write_opts = match profile {
        HardwareProfile::Standard => WriteOptions::default(),
        HardwareProfile::Ipod | HardwareProfile::Psp => WriteOptions::new().use_id3v23(true),
    };

    tag.set_title(metadata.title.clone());
    tag.set_artist(metadata.artist.clone());
    tag.set_album(metadata.album.clone());
    tag.insert_text(ItemKey::AlbumArtist, metadata.album_artist.clone());

    if let Some(genre) = &metadata.genre
        && !genre.is_empty()
    {
        tag.set_genre(genre.clone());
    }

    if let Some(track) = metadata.track_number {
        tag.set_track(track);
    }
    if let Some(track_total) = metadata.track_total {
        tag.set_track_total(track_total);
    }

    if let Some(disc) = metadata.disc_number {
        tag.set_disk(disc);
    }
    if let Some(disc_total) = metadata.disc_total {
        tag.set_disk_total(disc_total);
    }

    if let Some(year) = metadata.year
        && let Ok(y16) = u16::try_from(year)
    {
        tag.set_date(lofty::tag::items::Timestamp {
            year: y16,
            month: None,
            day: None,
            hour: None,
            minute: None,
            second: None,
        });
    }

    if let Some(bpm) = metadata.bpm
        && bpm > 0
        && primary_type != TagType::Mp4Ilst
    {
        let bpm_key = match primary_type {
            TagType::Id3v2 => ItemKey::IntegerBpm,
            _ => ItemKey::Bpm,
        };
        tag.insert_text(bpm_key, bpm.to_string());
    }

    if let Some(key) = metadata
        .initial_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        && primary_type != TagType::Mp4Ilst
    {
        tag.insert_text(ItemKey::InitialKey, key.to_string());
    }

    if metadata.is_compilation {
        tag.insert_text(ItemKey::FlagCompilation, "1".to_string());
    }

    if let Some(art) = artwork
        && !art.bytes.is_empty()
    {
        let mime = if art.mime_type.contains("png") {
            MimeType::Png
        } else if art.mime_type.contains("webp") {
            MimeType::Unknown("image/webp".to_string())
        } else {
            MimeType::Jpeg
        };

        let picture = Picture::unchecked(art.bytes.clone())
            .pic_type(PictureType::CoverFront)
            .mime_type(mime)
            .build();
        tag.push_picture(picture);
    }

    let allow_lyrics = *profile != HardwareProfile::Psp;
    let allow_sylt = *profile == HardwareProfile::Standard;

    let mut sylt_bytes_for_id3v2: Option<Vec<u8>> = None;

    if allow_lyrics {
        let plain_lyrics = metadata
            .lyrics
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| {
                metadata
                    .synced_lyrics
                    .as_deref()
                    .map(strip_lrc_timestamps)
                    .filter(|s| !s.is_empty())
            });

        let synced_raw = metadata
            .synced_lyrics
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        if primary_type == TagType::Id3v2 {
            if let Some(plain) = plain_lyrics {
                tag.insert_text(ItemKey::UnsyncLyrics, plain);
            }

            if allow_sylt
                && let Some(lrc) = synced_raw
            {
                let sylt_entries = parse_lrc_lines(lrc);
                if !sylt_entries.is_empty() {
                    let sylt = SynchronizedTextFrame::new(
                        TextEncoding::UTF8,
                        *b"XXX",
                        TimestampFormat::MS,
                        SyncTextContentType::Lyrics,
                        None,
                        sylt_entries,
                    );
                    let bytes = sylt.as_bytes(write_opts).map_err(|err| {
                        format!(
                            "Impossible d'encoder les paroles synchronisées SYLT pour {} : {err}",
                            target_path.display()
                        )
                    })?;
                    sylt_bytes_for_id3v2 = Some(bytes);
                }
            }
        } else if let Some(best_lyrics) = synced_raw.map(str::to_string).or(plain_lyrics) {
            tag.insert_text(ItemKey::Lyrics, best_lyrics);
        }
    }

    let is_id3v23_profile = matches!(profile, HardwareProfile::Ipod | HardwareProfile::Psp);
    if primary_type == TagType::Id3v2
        && (sylt_bytes_for_id3v2.is_some() || replaygain.is_some() || is_id3v23_profile)
    {
        let mut id3v2: Id3v2Tag = tag.into();
        if let Some(bytes) = sylt_bytes_for_id3v2 {
            id3v2.insert(Frame::Binary(BinaryFrame::new(
                FrameId::Valid(Cow::Borrowed("SYLT")),
                bytes,
            )));
        }
        // ID3v2.3 (iPod / Sony PSP) n'autorise pas l'encodage UTF-8 (0x03) :
        // les frames personnalisées `TXXX` doivent être encodées strictement en UTF-16 avec BOM (0x01).
        let txxx_encoding = if is_id3v23_profile {
            TextEncoding::UTF16
        } else {
            TextEncoding::UTF8
        };
        if let Some(rg) = replaygain {
            id3v2.insert(Frame::UserText(ExtendedTextFrame::new(
                txxx_encoding,
                "REPLAYGAIN_TRACK_GAIN".to_string(),
                rg.track_gain.clone(),
            )));
            id3v2.insert(Frame::UserText(ExtendedTextFrame::new(
                txxx_encoding,
                "REPLAYGAIN_TRACK_PEAK".to_string(),
                rg.track_peak.clone(),
            )));
        }
        if is_id3v23_profile {
            let upgraded_txxx: Vec<Frame<'static>> = (&id3v2)
                .into_iter()
                .filter_map(|frame| match frame {
                    Frame::UserText(ext) if ext.encoding != TextEncoding::UTF16 => {
                        Some(Frame::UserText(ExtendedTextFrame::new(
                            TextEncoding::UTF16,
                            ext.description.clone(),
                            ext.content.clone(),
                        )))
                    }
                    _ => None,
                })
                .collect();
            for frame in upgraded_txxx {
                id3v2.insert(frame);
            }
        }
        return id3v2.save_to_path(target_path, write_opts).map_err(|err| {
            format!(
                "Impossible d'écrire les nouveaux tags ID3v2 sur {} : {err}",
                target_path.display()
            )
        });
    }

    if primary_type == TagType::Mp4Ilst {
        let mut ilst: Ilst = tag.into();
        if let Some(bpm) = metadata.bpm
            && bpm > 0
        {
            // L'atome MP4 `tmpo` doit être encodé en entier signé big-endian (DataType 21),
            // jamais en chaîne UTF-8, pour être lu par Apple Music, ffprobe et les logiciels DJ.
            ilst.insert(Atom::new(
                AtomIdent::Fourcc(*b"tmpo"),
                AtomData::SignedInteger(i32::from(bpm)),
            ));
        }
        if let Some(key) = metadata
            .initial_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            ilst.insert(Atom::new(
                AtomIdent::Freeform {
                    mean: Cow::Borrowed("com.apple.iTunes"),
                    name: Cow::Borrowed("initialkey"),
                },
                AtomData::UTF8(key.to_string()),
            ));
        }
        if let Some(rg) = replaygain {
            ilst.insert(Atom::new(
                AtomIdent::Freeform {
                    mean: Cow::Borrowed("com.apple.iTunes"),
                    name: Cow::Borrowed("replaygain_track_gain"),
                },
                AtomData::UTF8(rg.track_gain.clone()),
            ));
            ilst.insert(Atom::new(
                AtomIdent::Freeform {
                    mean: Cow::Borrowed("com.apple.iTunes"),
                    name: Cow::Borrowed("replaygain_track_peak"),
                },
                AtomData::UTF8(rg.track_peak.clone()),
            ));
        }
        return ilst.save_to_path(target_path, write_opts).map_err(|err| {
            format!(
                "Impossible d'écrire les nouveaux tags MP4/M4A sur {} : {err}",
                target_path.display()
            )
        });
    }

    if let Some(rg) = replaygain {
        tag.insert_text(ItemKey::ReplayGainTrackGain, rg.track_gain.clone());
        tag.insert_text(ItemKey::ReplayGainTrackPeak, rg.track_peak.clone());
    }

    tag.save_to_path(target_path, write_opts).map_err(|err| {
        format!(
            "Impossible d'écrire les nouveaux tags sur {} : {err}",
            target_path.display()
        )
    })
}

/// Charge une pochette locale (`.jpg`, `.jpeg`, `.png`, `.webp`) sélectionnée manuellement.
pub fn load_local_artwork(path: &Path) -> Result<DownloadedArtwork, String> {
    if !path.is_file() {
        return Err(format!(
            "Fichier pochette introuvable : {}",
            path.display()
        ));
    }

    let bytes = std::fs::read(path).map_err(|err| {
        format!(
            "Impossible de lire la pochette locale {} : {err}",
            path.display()
        )
    })?;

    if bytes.is_empty() {
        return Err(format!("La pochette locale {} est vide.", path.display()));
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let mime_type = if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47]) || ext == "png" {
        "image/png".to_string()
    } else if (bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP")
        || ext == "webp"
    {
        "image/webp".to_string()
    } else {
        "image/jpeg".to_string()
    };

    Ok(DownloadedArtwork { bytes, mime_type })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::MetadataSource;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    /// Construit un fichier MP3 minimal valide (frames MPEG-1 Layer III 128kbps 44.1kHz)
    /// pour tester la lecture, la Table Rase et la réécriture complète via `lofty`.
    fn create_minimal_valid_mp3() -> PathBuf {
        static TEST_COUNTER: std::sync::atomic::AtomicUsize =
            std::sync::atomic::AtomicUsize::new(0);
        let seq = TEST_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock error")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "tagcrate_tag_test_{}_{}_{}.mp3",
            std::process::id(),
            nanos,
            seq
        ));

        // Header MPEG1 Layer III, no CRC, 128 kbps (0x90), 44100 Hz (0x00), Joint Stereo (0x64)
        // Taille d'une frame : floor(144 * 128000 / 44100) = 417 bytes
        let mut frame = vec![0u8; 417];
        frame[0] = 0xFF;
        frame[1] = 0xFB;
        frame[2] = 0x90;
        frame[3] = 0x64;

        let mut data = Vec::with_capacity(417 * 4);
        for _ in 0..4 {
            data.extend_from_slice(&frame);
        }

        fs::write(&path, data).expect("write synthetic mp3");
        path
    }

    #[test]
    fn table_rase_wipes_dirty_id3v1_and_id3v2_and_writes_clean_tags_with_artwork() {
        let mp3_path = create_minimal_valid_mp3();

        // 1. Injecter des tags sales ID3v2 + ID3v1 (commentaire mediahuman + encodeur parasite)
        let mut dirty_v2 = Tag::new(TagType::Id3v2);
        dirty_v2.set_title("01_bad_gyal_chulo_www.mediahuman.com".into());
        dirty_v2.set_comment("Downloaded via www.mediahuman.com free-mp3".into());
        dirty_v2.insert_text(ItemKey::EncoderSoftware, "free-mp3-ripper-v1".into());
        dirty_v2
            .save_to_path(&mp3_path, WriteOptions::default())
            .expect("save dirty v2");

        let mut dirty_v1 = Tag::new(TagType::Id3v1);
        dirty_v1.set_comment("www.mediahuman.com".into());
        dirty_v1
            .save_to_path(&mp3_path, WriteOptions::default())
            .expect("save dirty v1");

        // Vérifier que la détection en lecture seule repère bien les tags sales
        let before = read_existing_tags(&mp3_path).expect("read dirty tags");
        assert!(before.has_dirty_tags);
        assert_eq!(before.tag_count, 2);

        // 2. Exécuter Table Rase + écriture propre avec pochette binaire
        let clean_meta = TrackMetadata {
            title: "Chulo pt.2 (feat. Tokischa & Young Miko)".to_string(),
            artist: "Bad Gyal".to_string(),
            album_artist: "Bad Gyal".to_string(),
            album: "La Joia".to_string(),
            track_number: Some(4),
            track_total: Some(15),
            disc_number: Some(1),
            disc_total: Some(2),
            year: Some(2024),
            genre: Some("Urbano latino".to_string()),
            artwork_url: None,
            is_compilation: false,
            source: Some(MetadataSource::AppleMusic),
            lyrics: None,
            synced_lyrics: None,
            bpm: Some(128),
            initial_key: None,
        };

        let fake_jpeg = DownloadedArtwork {
            bytes: vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0x4A, 0x46, 0x49, 0x46],
            mime_type: "image/jpeg".to_string(),
        };

        write_clean_tags(&mp3_path, &clean_meta, Some(&fake_jpeg))
            .expect("write_clean_tags should succeed");

        // 3. Relire le fichier depuis zéro et vérifier la propreté intégrale
        let after_summary = read_existing_tags(&mp3_path).expect("read clean tags");
        assert!(!after_summary.has_dirty_tags);
        assert_eq!(after_summary.tag_count, 1, "ID3v1 sale doit être supprimé");
        if let Some(temp_art) = after_summary.embedded_artwork_path.as_deref() {
            assert!(Path::new(temp_art).is_file());
            let _ = fs::remove_file(temp_art);
        } else {
            panic!("embedded_artwork_path doit être extrait en lecture seule");
        }

        let reread = Probe::open(&mp3_path)
            .unwrap()
            .guess_file_type()
            .unwrap()
            .read()
            .unwrap();
        let tag = reread.primary_tag().expect("primary ID3v2 tag expected");

        assert_eq!(
            tag.title().as_deref(),
            Some("Chulo pt.2 (feat. Tokischa & Young Miko)")
        );
        assert_eq!(tag.artist().as_deref(), Some("Bad Gyal"));
        assert_eq!(tag.get_string(ItemKey::AlbumArtist), Some("Bad Gyal"));
        assert_eq!(tag.album().as_deref(), Some("La Joia"));
        assert_eq!(tag.track(), Some(4));
        assert_eq!(tag.track_total(), Some(15));
        assert_eq!(tag.disk(), Some(1));
        assert_eq!(tag.disk_total(), Some(2));
        assert_eq!(tag.genre().as_deref(), Some("Urbano latino"));
        assert_eq!(tag.comment(), None, "Commentaire publicitaire doit être purgé");
        assert_eq!(
            tag.get_string(ItemKey::EncoderSoftware),
            None,
            "Encodeur parasite doit être purgé"
        );
        assert_eq!(tag.pictures().len(), 1);
        assert_eq!(tag.pictures()[0].pic_type(), PictureType::CoverFront);
        assert_eq!(tag.pictures()[0].data(), fake_jpeg.bytes.as_slice());

        let _ = fs::remove_file(&mp3_path);
    }

    #[test]
    fn reads_existing_tags_including_album_artist_without_modifying_source() {
        let mp3_path = create_minimal_valid_mp3();

        let mut tag = Tag::new(TagType::Id3v2);
        tag.set_title("05 T mimi".into());
        tag.set_artist("Shay".into());
        tag.insert_text(ItemKey::AlbumArtist, "Shay".into());
        tag.set_album("Pourvu qu'il pleuve".into());
        tag.save_to_path(&mp3_path, WriteOptions::default())
            .expect("save id3v2 tags");

        let before_bytes = fs::read(&mp3_path).expect("read original bytes");
        let existing = read_existing_tags(&mp3_path).expect("read_existing_tags should succeed");
        let after_bytes = fs::read(&mp3_path).expect("re-read bytes");

        assert_eq!(before_bytes, after_bytes, "source file must remain untouched");
        assert_eq!(existing.title.as_deref(), Some("05 T mimi"));
        assert_eq!(existing.artist.as_deref(), Some("Shay"));
        assert_eq!(existing.album_artist.as_deref(), Some("Shay"));
        assert_eq!(existing.album.as_deref(), Some("Pourvu qu'il pleuve"));
        assert!(!existing.has_dirty_tags);

        let _ = fs::remove_file(&mp3_path);
    }

    #[test]
    fn writes_genius_lyrics_into_id3v2_tag() {
        let mp3_path = create_minimal_valid_mp3();
        let meta = TrackMetadata {
            title: "T mimi".to_string(),
            artist: "Shay".to_string(),
            album_artist: "Shay".to_string(),
            album: "Pourvu qu'il pleuve".to_string(),
            track_number: Some(5),
            track_total: Some(15),
            disc_number: Some(1),
            disc_total: Some(1),
            year: Some(2024),
            genre: Some("Hip-Hop/Rap".to_string()),
            artwork_url: None,
            is_compilation: false,
            source: Some(MetadataSource::AppleMusic),
            lyrics: Some("[Couplet 1]\nT mimi comme tout".to_string()),
            synced_lyrics: None,
            bpm: None,
            initial_key: None,
        };

        write_clean_tags(&mp3_path, &meta, None).expect("write_clean_tags with lyrics should pass");

        let reread = Probe::open(&mp3_path)
            .unwrap()
            .guess_file_type()
            .unwrap()
            .read()
            .unwrap();
        let tag = reread.primary_tag().expect("primary ID3v2 tag expected");
        assert_eq!(
            tag.get_string(ItemKey::UnsyncLyrics),
            Some("[Couplet 1]\nT mimi comme tout")
        );

        let _ = fs::remove_file(&mp3_path);
    }

    #[test]
    fn writes_synchronized_sylt_and_uslt_lyrics_into_mp3() {
        use lofty::config::ParseOptions;
        use lofty::mpeg::MpegFile;

        let mp3_path = create_minimal_valid_mp3();
        let lrc = "[00:01.25] Première ligne\n[00:05.50] Deuxième ligne";
        let meta = TrackMetadata {
            title: "Gatitas".to_string(),
            artist: "Bad Gyal".to_string(),
            album_artist: "Bad Gyal".to_string(),
            album: "Más Cara".to_string(),
            track_number: Some(1),
            track_total: Some(12),
            disc_number: Some(1),
            disc_total: Some(1),
            year: Some(2026),
            genre: Some("Latin".to_string()),
            artwork_url: None,
            is_compilation: false,
            source: Some(MetadataSource::AppleMusic),
            lyrics: Some("Première ligne\nDeuxième ligne".to_string()),
            synced_lyrics: Some(lrc.to_string()),
            bpm: None,
            initial_key: None,
        };

        let fake_jpeg = DownloadedArtwork {
            bytes: vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0x4A, 0x46, 0x49, 0x46],
            mime_type: "image/jpeg".to_string(),
        };

        write_clean_tags(&mp3_path, &meta, Some(&fake_jpeg))
            .expect("write_clean_tags with SYLT and artwork should pass");

        let reread = Probe::open(&mp3_path)
            .unwrap()
            .guess_file_type()
            .unwrap()
            .read()
            .unwrap();
        let primary = reread.primary_tag().expect("primary ID3v2 tag expected");
        assert_eq!(primary.pictures().len(), 1, "APIC artwork must be preserved alongside SYLT");
        assert_eq!(primary.pictures()[0].data(), fake_jpeg.bytes.as_slice());
        assert_eq!(
            primary.get_string(ItemKey::UnsyncLyrics),
            Some("Première ligne\nDeuxième ligne")
        );

        let mut file = fs::File::open(&mp3_path).expect("open tagged mp3");
        let mpeg = MpegFile::read_from(&mut file, ParseOptions::new()).expect("parse mp3");
        let id3v2 = mpeg.id3v2().expect("id3v2 tag expected");
        let sylt_frame = id3v2
            .get(&FrameId::Valid(Cow::Borrowed("SYLT")))
            .expect("SYLT frame should exist");

        let Frame::Binary(bin) = sylt_frame else {
            panic!("SYLT frame should be parsed as Frame::Binary");
        };
        let parsed_sylt = SynchronizedTextFrame::parse(&bin.data, bin.flags())
            .expect("SYLT binary frame should decode cleanly");
        assert_eq!(
            parsed_sylt.content,
            vec![
                (1250, "Première ligne".to_string()),
                (5500, "Deuxième ligne".to_string()),
            ]
        );

        let _ = fs::remove_file(&mp3_path);
    }

    #[test]
    fn clears_embedded_artwork_cache_and_removes_targeted_file_safely() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock error")
            .as_nanos();
        let cache_dir = std::env::temp_dir().join(format!(
            "tagcrate_thumbs_test_{}_{}",
            std::process::id(),
            nanos
        ));
        let outside_file = std::env::temp_dir().join(format!(
            "tagcrate_outside_cover_{}_{}.jpg",
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&cache_dir).expect("create temp cache dir");

        let cover_a = cache_dir.join("cover_a.jpg");
        let cover_b = cache_dir.join("cover_b.png");
        fs::write(&cover_a, b"jpg-a").expect("write cover_a");
        fs::write(&cover_b, b"png-b").expect("write cover_b");
        fs::write(&outside_file, b"user-file").expect("write outside file");

        // Suppression ciblée autorisée uniquement dans le dossier cache
        assert!(remove_embedded_artwork_file_in(
            &cache_dir,
            &cover_a.to_string_lossy()
        ));
        assert!(!cover_a.exists());
        assert!(cover_b.is_file());

        // Refus strict pour tout fichier en dehors du dossier cache
        assert!(!remove_embedded_artwork_file_in(
            &cache_dir,
            &outside_file.to_string_lossy()
        ));
        assert!(outside_file.is_file());

        // Purge complète du dossier cache
        let removed =
            clear_embedded_artwork_cache_in(&cache_dir).expect("clear cache should succeed");
        assert_eq!(removed, 1);
        assert!(!cover_b.exists());

        let _ = fs::remove_dir_all(&cache_dir);
        let _ = fs::remove_file(&outside_file);
    }

    #[test]
    fn cleans_orphan_embedded_artworks_while_preserving_active_session_files() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock error")
            .as_nanos();
        let cache_dir = std::env::temp_dir().join(format!(
            "tagcrate_orphans_test_{}_{}",
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&cache_dir).expect("create temp orphan dir");

        let active_cover = cache_dir.join("cover_active.jpg");
        let orphan_cover = cache_dir.join("cover_orphan.jpg");
        fs::write(&active_cover, b"active").expect("write active");
        fs::write(&orphan_cover, b"orphan").expect("write orphan");

        let mut active_set = HashSet::new();
        active_set.insert(active_cover.clone());

        let removed = cleanup_orphan_embedded_artworks_in(&cache_dir, &active_set);
        assert_eq!(removed, 1);
        assert!(active_cover.is_file());
        assert!(!orphan_cover.exists());

        let _ = fs::remove_dir_all(&cache_dir);
    }

    #[test]
    fn writes_standard_tbpm_tag_when_bpm_is_positive_and_skips_zero() {
        let mp3_path = create_minimal_valid_mp3();
        let meta_with_bpm = TrackMetadata {
            title: "Get Lucky".to_string(),
            artist: "Daft Punk".to_string(),
            album_artist: "Daft Punk".to_string(),
            album: "Random Access Memories".to_string(),
            track_number: Some(8),
            track_total: Some(13),
            disc_number: Some(1),
            disc_total: Some(1),
            year: Some(2013),
            genre: Some("Electronic".to_string()),
            artwork_url: None,
            is_compilation: false,
            source: Some(MetadataSource::Deezer),
            lyrics: None,
            synced_lyrics: None,
            bpm: Some(116),
            initial_key: None,
        };

        write_clean_tags(&mp3_path, &meta_with_bpm, None)
            .expect("write_clean_tags with BPM should succeed");

        let reread = Probe::open(&mp3_path)
            .unwrap()
            .guess_file_type()
            .unwrap()
            .read()
            .unwrap();
        let primary = reread.primary_tag().expect("primary ID3v2 tag expected");
        assert_eq!(primary.get_string(ItemKey::IntegerBpm), Some("116"));

        let existing = read_existing_tags(&mp3_path).expect("read_existing_tags should parse bpm");
        assert_eq!(existing.bpm, Some(116));

        // Un BPM à 0 ne doit pas écrire de frame TBPM vide/invalide
        let mut meta_zero_bpm = meta_with_bpm;
        meta_zero_bpm.bpm = Some(0);
        write_clean_tags(&mp3_path, &meta_zero_bpm, None)
            .expect("write_clean_tags with 0 BPM should succeed");
        let reread_zero = Probe::open(&mp3_path)
            .unwrap()
            .guess_file_type()
            .unwrap()
            .read()
            .unwrap();
        let primary_zero = reread_zero.primary_tag().expect("primary ID3v2 tag expected");
        assert_eq!(primary_zero.get_string(ItemKey::IntegerBpm), None);
        assert_eq!(primary_zero.get_string(ItemKey::Bpm), None);

        let _ = fs::remove_file(&mp3_path);
    }

    #[test]
    fn writes_standard_tmpo_integer_atom_on_m4a() {
        let Some(ffmpeg_bin) = crate::ffmpeg::resolve_ffmpeg_binary() else {
            return;
        };

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock error")
            .as_nanos();
        let m4a_path = std::env::temp_dir().join(format!(
            "tagcrate_m4a_bpm_test_{}_{}.m4a",
            std::process::id(),
            nanos
        ));

        let status = crate::process_util::std_command(&ffmpeg_bin)
            .args([
                "-y",
                "-f",
                "lavfi",
                "-i",
                "anullsrc=r=44100:cl=stereo",
                "-t",
                "0.2",
                "-c:a",
                "aac",
                "-b:a",
                "128k",
            ])
            .arg(&m4a_path)
            .output()
            .expect("generate synthetic m4a with ffmpeg");
        assert!(
            status.status.success(),
            "ffmpeg should generate a valid synthetic m4a"
        );

        let meta = TrackMetadata {
            title: "Coconuts".to_string(),
            artist: "Kim Petras".to_string(),
            album_artist: "Kim Petras".to_string(),
            album: "Feed The Beast".to_string(),
            track_number: Some(4),
            track_total: Some(15),
            disc_number: Some(1),
            disc_total: Some(1),
            year: Some(2023),
            genre: Some("Pop".to_string()),
            artwork_url: None,
            is_compilation: false,
            source: Some(MetadataSource::Manual),
            lyrics: None,
            synced_lyrics: None,
            bpm: Some(128),
            initial_key: None,
        };

        write_clean_tags(&m4a_path, &meta, None)
            .expect("write_clean_tags on M4A with BPM should succeed");

        // 1. Vérifier l'atome binaire `tmpo` au format SignedInteger dans le conteneur MP4
        let mut file = fs::File::open(&m4a_path).expect("open tagged m4a");
        let mp4 = lofty::mp4::Mp4File::read_from(&mut file, ParseOptions::new())
            .expect("parse tagged m4a");
        let ilst = mp4.ilst().expect("MP4 ilst tag expected");
        let tmpo_atom = ilst
            .get(&AtomIdent::Fourcc(*b"tmpo"))
            .expect("tmpo atom expected in MP4 ilst");
        assert_eq!(tmpo_atom.data().next(), Some(&AtomData::SignedInteger(128)));

        // 2. Vérifier la relecture via read_existing_tags
        let existing = read_existing_tags(&m4a_path).expect("read_existing_tags on M4A");
        assert_eq!(existing.bpm, Some(128));
        assert_eq!(existing.title.as_deref(), Some("Coconuts"));
        assert_eq!(existing.artist.as_deref(), Some("Kim Petras"));

        let _ = fs::remove_file(&m4a_path);
    }

    #[test]
    fn writes_and_reads_replaygain_tags_on_mp3_and_m4a() {
        let rg = ReplayGainValues {
            track_gain: "-2.35 dB".to_string(),
            track_peak: "0.988553".to_string(),
        };

        let meta = TrackMetadata {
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
            source: Some(MetadataSource::AppleMusic),
            lyrics: None,
            synced_lyrics: None,
            bpm: Some(123),
            initial_key: None,
        };

        // 1. MP3 (ID3v2 TXXX REPLAYGAIN_TRACK_GAIN & REPLAYGAIN_TRACK_PEAK)
        let mp3_path = create_minimal_valid_mp3();
        write_clean_tags_for_profile_with_replaygain(
            &mp3_path,
            &meta,
            None,
            &HardwareProfile::Standard,
            Some(&rg),
        )
        .expect("write ReplayGain tags on MP3 should succeed");

        let reread_mp3 = Probe::open(&mp3_path)
            .expect("open MP3")
            .guess_file_type()
            .expect("guess MP3 type")
            .read()
            .expect("read MP3 tags");
        let primary_mp3 = reread_mp3.primary_tag().expect("primary ID3v2 tag");
        assert_eq!(
            primary_mp3.get_string(ItemKey::ReplayGainTrackGain),
            Some("-2.35 dB")
        );
        assert_eq!(
            primary_mp3.get_string(ItemKey::ReplayGainTrackPeak),
            Some("0.988553")
        );
        let _ = fs::remove_file(&mp3_path);

        // 2. M4A (atomes freeform com.apple.iTunes:replaygain_track_gain & replaygain_track_peak)
        let Some(ffmpeg_bin) = crate::ffmpeg::resolve_ffmpeg_binary() else {
            return;
        };

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock error")
            .as_nanos();
        let m4a_path = std::env::temp_dir().join(format!(
            "tagcrate_m4a_rg_test_{}_{}.m4a",
            std::process::id(),
            nanos
        ));

        let status = crate::process_util::std_command(&ffmpeg_bin)
            .args([
                "-y",
                "-f",
                "lavfi",
                "-i",
                "anullsrc=r=44100:cl=stereo",
                "-t",
                "0.2",
                "-c:a",
                "aac",
                "-b:a",
                "128k",
            ])
            .arg(&m4a_path)
            .output()
            .expect("generate synthetic m4a with ffmpeg");
        assert!(status.status.success());

        write_clean_tags_for_profile_with_replaygain(
            &m4a_path,
            &meta,
            None,
            &HardwareProfile::Standard,
            Some(&rg),
        )
        .expect("write ReplayGain tags on M4A should succeed");

        let mut file = fs::File::open(&m4a_path).expect("open tagged m4a");
        let mp4 = lofty::mp4::Mp4File::read_from(&mut file, ParseOptions::new())
            .expect("parse tagged m4a");
        let ilst = mp4.ilst().expect("MP4 ilst tag expected");
        let gain_atom = ilst
            .get(&AtomIdent::Freeform {
                mean: Cow::Borrowed("com.apple.iTunes"),
                name: Cow::Borrowed("replaygain_track_gain"),
            })
            .expect("replaygain_track_gain freeform atom expected");
        assert_eq!(
            gain_atom.data().next(),
            Some(&AtomData::UTF8("-2.35 dB".to_string()))
        );
        let peak_atom = ilst
            .get(&AtomIdent::Freeform {
                mean: Cow::Borrowed("com.apple.iTunes"),
                name: Cow::Borrowed("replaygain_track_peak"),
            })
            .expect("replaygain_track_peak freeform atom expected");
        assert_eq!(
            peak_atom.data().next(),
            Some(&AtomData::UTF8("0.988553".to_string()))
        );

        let _ = fs::remove_file(&m4a_path);
    }

    #[test]
    fn writes_and_reads_initial_key_on_mp3_and_m4a() {
        let meta = TrackMetadata {
            title: "Around the World".to_string(),
            artist: "Daft Punk".to_string(),
            album_artist: "Daft Punk".to_string(),
            album: "Homework".to_string(),
            track_number: Some(7),
            track_total: Some(16),
            disc_number: Some(1),
            disc_total: Some(1),
            year: Some(1997),
            genre: Some("Electronic".to_string()),
            artwork_url: None,
            is_compilation: false,
            source: Some(MetadataSource::AppleMusic),
            lyrics: None,
            synced_lyrics: None,
            bpm: Some(121),
            initial_key: Some("8A".to_string()),
        };

        // 1. MP3 (TKEY via ItemKey::InitialKey)
        let mp3_path = create_minimal_valid_mp3();
        write_clean_tags(&mp3_path, &meta, None).expect("write TKEY on MP3 should succeed");

        let existing_mp3 = read_existing_tags(&mp3_path).expect("read existing MP3 tags");
        assert_eq!(existing_mp3.initial_key.as_deref(), Some("8A"));
        let _ = fs::remove_file(&mp3_path);

        // 2. M4A (----:com.apple.iTunes:initialkey)
        let Some(ffmpeg_bin) = crate::ffmpeg::resolve_ffmpeg_binary() else {
            return;
        };

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock error")
            .as_nanos();
        let m4a_path = std::env::temp_dir().join(format!(
            "tagcrate_m4a_key_test_{}_{}.m4a",
            std::process::id(),
            nanos
        ));

        let status = crate::process_util::std_command(&ffmpeg_bin)
            .args([
                "-y",
                "-f",
                "lavfi",
                "-i",
                "anullsrc=r=44100:cl=stereo",
                "-t",
                "0.2",
                "-c:a",
                "aac",
                "-b:a",
                "128k",
            ])
            .arg(&m4a_path)
            .output()
            .expect("generate synthetic m4a with ffmpeg");
        assert!(status.status.success());

        write_clean_tags(&m4a_path, &meta, None).expect("write initialkey on M4A should succeed");

        let mut file = fs::File::open(&m4a_path).expect("open tagged m4a");
        let mp4 = lofty::mp4::Mp4File::read_from(&mut file, ParseOptions::new())
            .expect("parse tagged m4a");
        let ilst = mp4.ilst().expect("MP4 ilst tag expected");
        let key_atom = ilst
            .get(&AtomIdent::Freeform {
                mean: Cow::Borrowed("com.apple.iTunes"),
                name: Cow::Borrowed("initialkey"),
            })
            .expect("initialkey freeform atom expected");
        assert_eq!(
            key_atom.data().next(),
            Some(&AtomData::UTF8("8A".to_string()))
        );

        let existing_m4a = read_existing_tags(&m4a_path).expect("read existing M4A tags");
        assert_eq!(existing_m4a.initial_key.as_deref(), Some("8A"));

        let _ = fs::remove_file(&m4a_path);
    }

    #[test]
    fn encodes_id3v23_txxx_frames_strictly_in_utf16_with_bom_for_ipod_and_psp() {
        for profile in [HardwareProfile::Ipod, HardwareProfile::Psp] {
            let mp3_path = create_minimal_valid_mp3();
            let meta = TrackMetadata {
                title: "Étoile d'Été".to_string(),
                artist: "Beyoncé".to_string(),
                album_artist: "Beyoncé".to_string(),
                album: "Renaissance".to_string(),
                track_number: Some(2),
                track_total: Some(16),
                disc_number: Some(1),
                disc_total: Some(1),
                year: Some(2022),
                genre: Some("Pop".to_string()),
                artwork_url: None,
                is_compilation: false,
                source: Some(MetadataSource::AppleMusic),
                lyrics: None,
                synced_lyrics: None,
                bpm: Some(118),
                initial_key: Some("8A".to_string()),
            };
            let rg = ReplayGainValues {
                track_gain: "-2.40 dB".to_string(),
                track_peak: "0.950000".to_string(),
            };

            write_clean_tags_for_profile_with_replaygain(
                &mp3_path,
                &meta,
                None,
                &profile,
                Some(&rg),
            )
            .expect("ID3v2.3 write with TXXX should succeed");

            let raw = fs::read(&mp3_path).expect("read tagged mp3 bytes");
            assert!(raw.len() > 20);
            // En-tête ID3v2.3 : "ID3", version majeure 3, révision 0
            assert_eq!(&raw[0..5], b"ID3\x03\x00", "ID3v2.3 header expected");

            // Localiser chaque frame TXXX dans le flux binaire et vérifier l'octet d'encodage 0x01 + BOM UTF-16
            let mut found_txxx = 0usize;
            let mut cursor = 10usize;
            while cursor + 10 <= raw.len() {
                if &raw[cursor..cursor + 4] == b"TXXX" {
                    let frame_size = u32::from_be_bytes([
                        raw[cursor + 4],
                        raw[cursor + 5],
                        raw[cursor + 6],
                        raw[cursor + 7],
                    ]) as usize;
                    let payload_start = cursor + 10;
                    let payload_end = (payload_start + frame_size).min(raw.len());
                    let payload = &raw[payload_start..payload_end];
                    assert!(payload.len() >= 5, "TXXX payload too short");
                    // Byte 0 = 0x01 (UTF-16 with BOM, strict ID3v2.3 — jamais 0x03 UTF-8)
                    assert_eq!(
                        payload[0], 0x01,
                        "TXXX frame for {profile:?} must use UTF-16 BOM encoding (0x01), got 0x{:02x}",
                        payload[0]
                    );
                    let bom = &payload[1..3];
                    assert!(
                        bom == [0xFF, 0xFE] || bom == [0xFE, 0xFF],
                        "TXXX UTF-16 BOM missing for {profile:?}: {bom:?}"
                    );
                    found_txxx += 1;
                    cursor = payload_end;
                } else {
                    cursor += 1;
                }
            }
            assert!(
                found_txxx >= 2,
                "Expected at least 2 TXXX ReplayGain frames for {profile:?}, found {found_txxx}"
            );

            let _ = fs::remove_file(&mp3_path);
        }
    }

    #[test]
    fn reads_and_preserves_full_existing_metadata_fields_for_review_queue() {
        let mp3_path = create_minimal_valid_mp3();
        let meta = TrackMetadata {
            title: "Midnight Groove".to_string(),
            artist: "Justice".to_string(),
            album_artist: "Justice".to_string(),
            album: "Cross".to_string(),
            track_number: Some(4),
            track_total: Some(12),
            disc_number: Some(2),
            disc_total: Some(2),
            year: Some(2007),
            genre: Some("Electronic".to_string()),
            artwork_url: None,
            is_compilation: true,
            source: Some(MetadataSource::Manual),
            lyrics: Some("Dance floor lights".to_string()),
            synced_lyrics: None,
            bpm: Some(126),
            initial_key: Some("9A".to_string()),
        };

        write_clean_tags(&mp3_path, &meta, None).expect("write full tags");
        let existing = read_existing_tags(&mp3_path).expect("read existing tags");
        assert_eq!(existing.title.as_deref(), Some("Midnight Groove"));
        assert_eq!(existing.artist.as_deref(), Some("Justice"));
        assert_eq!(existing.album_artist.as_deref(), Some("Justice"));
        assert_eq!(existing.album.as_deref(), Some("Cross"));
        assert_eq!(existing.year, Some(2007));
        assert_eq!(existing.genre.as_deref(), Some("Electronic"));
        assert_eq!(existing.track_number, Some(4));
        assert_eq!(existing.track_total, Some(12));
        assert_eq!(existing.disc_number, Some(2));
        assert_eq!(existing.disc_total, Some(2));
        assert_eq!(existing.is_compilation, Some(true));
        assert_eq!(existing.lyrics.as_deref(), Some("Dance floor lights"));
        assert_eq!(existing.bpm, Some(126));
        assert_eq!(existing.initial_key.as_deref(), Some("9A"));

        let _ = fs::remove_file(&mp3_path);
    }

    #[test]
    fn purges_duplicate_apic_frames_and_keeps_single_front_cover() {
        let mp3_path = create_minimal_valid_mp3();

        // Injecter 2 frames APIC résiduelles (CoverFront + CoverBack)
        let mut dirty = Tag::new(TagType::Id3v2);
        dirty.set_title("Dirty Cover Track".to_string());
        dirty.push_picture(
            Picture::unchecked(vec![0xFF, 0xD8, 0xFF, 0xD9])
                .pic_type(PictureType::CoverFront)
                .mime_type(MimeType::Jpeg)
                .build(),
        );
        dirty.push_picture(
            Picture::unchecked(vec![0x89, b'P', b'N', b'G'])
                .pic_type(PictureType::CoverBack)
                .mime_type(MimeType::Png)
                .build(),
        );
        dirty
            .save_to_path(&mp3_path, WriteOptions::default())
            .expect("save dirty dual APIC");

        let before = Probe::open(&mp3_path)
            .unwrap()
            .guess_file_type()
            .unwrap()
            .read()
            .unwrap();
        assert_eq!(before.primary_tag().unwrap().pictures().len(), 2);

        let clean_meta = TrackMetadata {
            title: "Clean Cover Track".to_string(),
            artist: "Artist".to_string(),
            album_artist: "Artist".to_string(),
            album: "Clean Cover Track - Single".to_string(),
            track_number: Some(1),
            track_total: Some(1),
            disc_number: None,
            disc_total: None,
            year: Some(2026),
            genre: Some("Pop".to_string()),
            artwork_url: None,
            is_compilation: false,
            source: Some(MetadataSource::Manual),
            lyrics: None,
            synced_lyrics: None,
            bpm: None,
            initial_key: None,
        };
        let baseline_jpeg = DownloadedArtwork {
            bytes: vec![
                0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x00, 0x01, 0x00, 0x01, 0x01, 0x01,
                0x11, 0x00, 0xFF, 0xD9,
            ],
            mime_type: "image/jpeg".to_string(),
        };

        write_clean_tags(&mp3_path, &clean_meta, Some(&baseline_jpeg))
            .expect("write clean single APIC");

        let after = Probe::open(&mp3_path)
            .unwrap()
            .guess_file_type()
            .unwrap()
            .read()
            .unwrap();
        let tag = after.primary_tag().expect("clean tag expected");
        assert_eq!(tag.pictures().len(), 1, "strictly 1 APIC frame expected");
        assert_eq!(tag.pictures()[0].pic_type(), PictureType::CoverFront);
        assert_eq!(tag.pictures()[0].mime_type(), Some(&MimeType::Jpeg));

        let _ = fs::remove_file(&mp3_path);
    }
}
