//! Module d'export sécurisé non destructif (SPECIFICATIONS.md §5).
//!
//! Ne jamais écraser les fichiers originaux : tous les exports sont écrits dans
//! `Documents/TagCrate_Export` en mode Plat ou Dynamique après copie préalable.

pub mod path_guard;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static PROBE_SEQ: AtomicU64 = AtomicU64::new(0);

use crate::api::apple_music::DownloadedArtwork;
use crate::ffmpeg;
use crate::key_detect;
use crate::models::{
    AudioNormalizationMode, ExportFormatMode, ExportMode, HardwareProfile, KeyFormat, TrackMetadata,
};
use crate::tagger;
use crate::tagger::sanitizer::sanitize_metadata_for_profile;

pub const DEFAULT_EXPORT_DIR_NAME: &str = "TagCrate_Export";

/// Résout le dossier d'export cible : utilise le chemin personnalisé s'il est renseigné,
/// sinon se replie sur `<Documents>/TagCrate_Export`.
pub fn resolve_export_root_path(
    default_documents_dir: &Path,
    custom_export_dir: Option<&str>,
) -> PathBuf {
    if let Some(custom) = custom_export_dir.map(str::trim).filter(|s| !s.is_empty()) {
        return PathBuf::from(custom);
    }
    default_documents_dir.join(DEFAULT_EXPORT_DIR_NAME)
}

/// Vérifie que le dossier d'export existe (ou peut être créé) et est accessible en écriture
/// avant de lancer un lot (utile pour un disque externe, une clé USB ou une PSP montée).
pub fn validate_writable_export_dir(dir: &Path) -> Result<PathBuf, String> {
    if dir.as_os_str().is_empty() {
        return Err("Le dossier d'export spécifié est vide.".to_string());
    }

    if dir.exists() && !dir.is_dir() {
        return Err(format!(
            "Le chemin d'export n'est pas un dossier valide : {}",
            dir.display()
        ));
    }

    fs::create_dir_all(dir).map_err(|err| {
        format!(
            "Impossible de préparer le dossier d'export {} : {err}",
            dir.display()
        )
    })?;

    let seq = PROBE_SEQ.fetch_add(1, Ordering::Relaxed);
    let probe_path = dir.join(format!(
        ".tagcrate_write_probe_{}_{seq}",
        std::process::id()
    ));
    fs::write(&probe_path, b"ok").map_err(|err| {
        format!(
            "Le dossier d'export {} n'est pas accessible en écriture : {err}",
            dir.display()
        )
    })?;
    let _ = fs::remove_file(&probe_path);

    Ok(dir.to_path_buf())
}

/// Exporte une piste de manière strictement non destructive (profil `Standard`, mode `Passthrough`).
pub fn export_single_track(
    source_path: &Path,
    export_root: &Path,
    mode: ExportMode,
    metadata: &TrackMetadata,
    artwork: Option<&DownloadedArtwork>,
) -> Result<PathBuf, String> {
    export_single_track_with_profile(
        source_path,
        export_root,
        mode,
        ExportFormatMode::Passthrough,
        HardwareProfile::Standard,
        metadata,
        artwork,
    )
}

/// Exporte une piste selon le mode d'arborescence, le format audio (Passthrough / Force MP3 320k)
/// et le profil matériel (`Standard`, `iPod`, `PSP`), sans normalisation audio.
pub fn export_single_track_with_profile(
    source_path: &Path,
    export_root: &Path,
    mode: ExportMode,
    format_mode: ExportFormatMode,
    hardware_profile: HardwareProfile,
    metadata: &TrackMetadata,
    artwork: Option<&DownloadedArtwork>,
) -> Result<PathBuf, String> {
    export_single_track_with_options(
        source_path,
        export_root,
        mode,
        format_mode,
        hardware_profile,
        AudioNormalizationMode::Off,
        KeyFormat::Camelot,
        metadata,
        artwork,
    )
}

/// Exporte une piste selon le mode d'arborescence, le format audio, le profil matériel,
/// le mode de normalisation audio (`Off` / `ReplayGain` / `Loudnorm`) et le format de tonalité (`KeyFormat`).
#[allow(clippy::too_many_arguments)]
pub fn export_single_track_with_options(
    source_path: &Path,
    export_root: &Path,
    mode: ExportMode,
    format_mode: ExportFormatMode,
    hardware_profile: HardwareProfile,
    normalization_mode: AudioNormalizationMode,
    key_format: KeyFormat,
    metadata: &TrackMetadata,
    artwork: Option<&DownloadedArtwork>,
) -> Result<PathBuf, String> {
    if !source_path.is_file() {
        return Err(format!(
            "Fichier source introuvable : {}",
            source_path.display()
        ));
    }

    let source_ext = source_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("mp3");

    let transcode_target =
        ffmpeg::resolve_transcode_target(&hardware_profile, &format_mode, source_ext);
    let target_ext = transcode_target.target_extension(source_ext);

    let normalized_metadata = tagger::rules::enforce_nomenclature_rules(metadata);
    let mut clean_metadata =
        sanitize_metadata_for_profile(&normalized_metadata, &hardware_profile);
    clean_metadata.initial_key = clean_metadata
        .initial_key
        .as_deref()
        .and_then(|raw| key_detect::format_key_for_preference(raw, key_format));

    let desired_path = path_guard::build_export_path_for_profile(
        export_root,
        mode,
        &clean_metadata,
        target_ext,
        &hardware_profile,
    );
    // Réservation atomique (mutex + create_new) pour empêcher toute race condition entre workers parallèles.
    let dest_path = path_guard::reserve_non_colliding_path(&desired_path, source_path)?;
    let mut reserved_guard = ffmpeg::TempFileGuard::new(dest_path.clone());

    if let (Ok(canon_src), Ok(canon_dst)) =
        (fs::canonicalize(source_path), fs::canonicalize(&dest_path))
        && canon_src == canon_dst
    {
        return Err("Sécurité : le chemin d'export cible correspond au fichier source.".to_string());
    }

    let parent = dest_path.parent().ok_or_else(|| {
        format!(
            "Impossible de déterminer le dossier parent pour {}",
            dest_path.display()
        )
    })?;

    // Passe 1 EBU R128 (`loudnorm`) si la normalisation est activée (ReplayGain ou Loudnorm).
    // Si la piste est silencieuse/inmesurable (`-inf` / `NaN`), `measurement` vaut `None`
    // et l'export continue proprement sans échouer.
    let loudnorm_measurement = match normalization_mode {
        AudioNormalizationMode::Off => None,
        AudioNormalizationMode::ReplayGain | AudioNormalizationMode::Loudnorm => {
            let target_lufs = ffmpeg::target_lufs_for_profile(&hardware_profile);
            ffmpeg::measure_loudnorm(source_path, target_lufs).map_err(|err| err.to_string())?
        }
    };

    let needs_transcode = transcode_target.needs_transcode();
    let apply_loudnorm_pass2 =
        normalization_mode == AudioNormalizationMode::Loudnorm && needs_transcode;

    // Travaille toujours sur un fichier temporaire unique (PID + séquence atomique + horodatage)
    // avec garde RAII afin qu'aucun fichier temporaire `.tmp` ne traîne en cas d'erreur.
    let mut work_guard = ffmpeg::TempFileGuard::new(ffmpeg::unique_ffmpeg_temp_path(
        parent,
        "tagcrate_work",
        target_ext,
    ));

    if needs_transcode {
        let pass2_measurement = if apply_loudnorm_pass2 {
            loudnorm_measurement.as_ref()
        } else {
            None
        };
        ffmpeg::transcode_audio_with_loudnorm(
            source_path,
            work_guard.path(),
            transcode_target,
            pass2_measurement,
        )
        .map_err(|err| err.to_string())?;
    } else {
        fs::copy(source_path, work_guard.path()).map_err(|err| {
            format!(
                "Impossible de copier {} vers {} : {err}",
                source_path.display(),
                dest_path.display()
            )
        })?;
    }

    // Tags ReplayGain :
    // - Si passe 2 `loudnorm` appliquée sur le fichier transcodé : écrit +0.00 dB / peak -1 dBTP
    //   pour que les lecteurs compatibles n'appliquent pas le gain deux fois.
    // - Sinon (mode ReplayGain ou repli silencieux Loudnorm sur Standard + Original) :
    //   écrit le gain mesuré non destructif.
    let replaygain_tags = match (&loudnorm_measurement, apply_loudnorm_pass2) {
        (Some(_), true) => Some(ffmpeg::normalized_replaygain_values()),
        (Some(measurement), false) => ffmpeg::compute_replaygain_values(measurement),
        (None, _) => None,
    };

    let prepared_artwork = ffmpeg::prepare_artwork_for_profile(artwork, &hardware_profile);

    tagger::write_clean_tags_for_profile_with_replaygain(
        work_guard.path(),
        &clean_metadata,
        prepared_artwork.as_ref(),
        &hardware_profile,
        replaygain_tags.as_ref(),
    )?;

    // Validation finale : remplacement atomique du fichier sentinelle réservé.
    path_guard::commit_temp_to_reserved(work_guard.path(), &dest_path)?;
    work_guard.disarm();
    reserved_guard.disarm();

    if hardware_profile == HardwareProfile::Standard
        && let Some(synced) = clean_metadata
            .synced_lyrics
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        let lrc_path = dest_path.with_extension("lrc");
        let _ = fs::write(lrc_path, format!("{synced}\n"));
    }

    Ok(dest_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::MetadataSource;
    use lofty::config::WriteOptions;
    use lofty::prelude::*;
    use lofty::probe::Probe;
    use lofty::tag::{Tag, TagType};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn create_dirty_mp3_fixture(dir: &Path, name: &str) -> PathBuf {
        fs::create_dir_all(dir).expect("create source dir");
        let path = dir.join(name);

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

        let mut dirty_tag = Tag::new(TagType::Id3v2);
        dirty_tag.set_comment("Downloaded from www.mediahuman.com".to_string());
        dirty_tag.set_title("dirty_raw_title".to_string());
        dirty_tag
            .save_to_path(&path, WriteOptions::default())
            .expect("inject dirty tag");

        path
    }

    #[test]
    fn exports_non_destructively_preserving_source_and_writing_full_internal_tags() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock error")
            .as_nanos();
        let base_dir = std::env::temp_dir().join(format!("TagCrate_Export_test_{nanos}"));
        let source_dir = base_dir.join("source");
        let export_dir = base_dir.join("TagCrate_Export");

        let source_file = create_dirty_mp3_fixture(&source_dir, "01_dirty_rip.mp3");
        let original_bytes = fs::read(&source_file).expect("read original bytes");

        let long_full_title = format!(
            "Epic Track Version {}",
            "Extraordinary Symphony Part ".repeat(10)
        );
        let meta = TrackMetadata {
            title: long_full_title.clone(),
            artist: "Bad Gyal".to_string(),
            album_artist: "Bad Gyal".to_string(),
            album: "La Joia Deluxe Edition".to_string(),
            track_number: Some(3),
            track_total: Some(12),
            disc_number: Some(1),
            disc_total: Some(2),
            year: Some(2024),
            genre: Some("Urbano latino".to_string()),
            artwork_url: None,
            is_compilation: false,
            source: Some(MetadataSource::AppleMusic),
            lyrics: None,
            synced_lyrics: Some("[00:05.00] Linea sincronizada".to_string()),
            bpm: Some(124),
            initial_key: None,
        };

        let exported_path = export_single_track(
            &source_file,
            &export_dir,
            ExportMode::Dynamic,
            &meta,
            None,
        )
        .expect("export should succeed");

        // 1. Le fichier original doit être strictement intact octet par octet
        let source_bytes_after = fs::read(&source_file).expect("re-read original bytes");
        assert_eq!(
            original_bytes, source_bytes_after,
            "original file must never be altered"
        );

        // 2. Le chemin physique respecte la limite Windows et se termine par ....mp3
        let exported_len = exported_path.to_string_lossy().chars().count();
        assert!(exported_len <= path_guard::WINDOWS_MAX_PATH_SAFE);
        assert!(exported_path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .ends_with("....mp3"));

        // 3. Les tags internes conservent le titre complet et sont purgés de mediahuman
        let reread = Probe::open(&exported_path)
            .unwrap()
            .guess_file_type()
            .unwrap()
            .read()
            .unwrap();
        let clean_tag = reread.primary_tag().expect("clean tag expected");
        assert_eq!(clean_tag.title().as_deref(), Some(long_full_title.trim()));
        assert_eq!(clean_tag.get_string(ItemKey::AlbumArtist), Some("Bad Gyal"));
        assert_eq!(clean_tag.comment(), None);

        let lrc_path = exported_path.with_extension("lrc");
        assert!(lrc_path.is_file(), "sidecar .lrc file should be exported alongside track");
        assert_eq!(
            fs::read_to_string(&lrc_path).unwrap(),
            "[00:05.00] Linea sincronizada\n"
        );

        let _ = fs::remove_dir_all(&base_dir);
    }

    #[test]
    fn exports_ipod_profile_with_fat32_sanitization_and_no_lrc_sidecar() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock error")
            .as_nanos();
        let base_dir = std::env::temp_dir().join(format!("tagcrate_ipod_test_{nanos}"));
        let source_dir = base_dir.join("source");
        let export_dir = base_dir.join("TagCrate_Export");

        let source_file = create_dirty_mp3_fixture(&source_dir, "ipod_source.mp3");
        let meta = TrackMetadata {
            title: "Étoile 🔥".to_string(),
            artist: "Beyoncé ★".to_string(),
            album_artist: "Beyoncé ★".to_string(),
            album: "Renaissance ✨".to_string(),
            track_number: Some(1),
            track_total: Some(16),
            disc_number: Some(1),
            disc_total: Some(1),
            year: Some(2022),
            genre: Some("Pop".to_string()),
            artwork_url: None,
            is_compilation: false,
            source: Some(MetadataSource::AppleMusic),
            lyrics: Some("Hello iPod".to_string()),
            synced_lyrics: Some("[00:01.00] Hello iPod".to_string()),
            bpm: None,
            initial_key: None,
        };

        let exported_path = export_single_track_with_profile(
            &source_file,
            &export_dir,
            ExportMode::Flat,
            ExportFormatMode::Passthrough,
            HardwareProfile::Ipod,
            &meta,
            None,
        )
        .expect("iPod export should succeed");

        let file_name = exported_path.file_name().unwrap().to_string_lossy();
        assert_eq!(file_name, "Beyoncé - Étoile.mp3");
        assert!(
            !exported_path.with_extension("lrc").exists(),
            "iPod profile must not write .lrc sidecar"
        );

        let reread = Probe::open(&exported_path)
            .unwrap()
            .guess_file_type()
            .unwrap()
            .read()
            .unwrap();
        let tag = reread.primary_tag().expect("ID3v2.3 tag expected");
        assert_eq!(tag.title().as_deref(), Some("Étoile"));
        assert_eq!(tag.artist().as_deref(), Some("Beyoncé"));
        assert_eq!(tag.get_string(ItemKey::UnsyncLyrics), Some("Hello iPod"));

        let _ = fs::remove_dir_all(&base_dir);
    }

    #[test]
    fn resolves_custom_vs_default_export_dir_and_validates_writability() {
        let default_docs = std::env::temp_dir().join("tagcrate_fake_docs");
        assert_eq!(
            resolve_export_root_path(&default_docs, None),
            default_docs.join(DEFAULT_EXPORT_DIR_NAME)
        );
        assert_eq!(
            resolve_export_root_path(&default_docs, Some("   ")),
            default_docs.join(DEFAULT_EXPORT_DIR_NAME)
        );

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock error")
            .as_nanos();
        let custom_dir = std::env::temp_dir().join(format!(
            "tagcrate_custom_export_{}_{}",
            std::process::id(),
            nanos
        ));
        let resolved =
            resolve_export_root_path(&default_docs, Some(custom_dir.to_string_lossy().as_ref()));
        assert_eq!(resolved, custom_dir);

        let validated =
            validate_writable_export_dir(&resolved).expect("custom temp dir should be writable");
        assert!(validated.is_dir());

        let file_not_dir = validated.join("not_a_dir.txt");
        fs::write(&file_not_dir, b"x").expect("create regular file");
        assert!(validate_writable_export_dir(&file_not_dir).is_err());

        let _ = fs::remove_dir_all(&custom_dir);
    }

    #[test]
    fn parallel_exports_of_same_track_never_collide_or_leave_temp_files() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock error")
            .as_nanos();
        let base_dir = std::env::temp_dir().join(format!(
            "tagcrate_parallel_export_{}_{}",
            std::process::id(),
            nanos
        ));
        let source_dir = base_dir.join("source");
        let export_dir = base_dir.join("export");
        let source_file = create_dirty_mp3_fixture(&source_dir, "parallel_source.mp3");

        let meta = TrackMetadata {
            title: "Concurrent Beat".to_string(),
            artist: "Daft Punk".to_string(),
            album_artist: "Daft Punk".to_string(),
            album: "Alive".to_string(),
            track_number: Some(1),
            track_total: Some(10),
            disc_number: Some(1),
            disc_total: Some(1),
            year: Some(2007),
            genre: Some("Electronic".to_string()),
            artwork_url: None,
            is_compilation: false,
            source: Some(MetadataSource::Manual),
            lyrics: None,
            synced_lyrics: None,
            bpm: Some(125),
            initial_key: Some("8A".to_string()),
        };

        let mut handles = Vec::new();
        for _ in 0..4 {
            let src = source_file.clone();
            let exp = export_dir.clone();
            let m = meta.clone();
            handles.push(std::thread::spawn(move || {
                export_single_track_with_options(
                    &src,
                    &exp,
                    ExportMode::Flat,
                    ExportFormatMode::Passthrough,
                    HardwareProfile::Standard,
                    AudioNormalizationMode::Off,
                    KeyFormat::Camelot,
                    &m,
                    None,
                )
            }));
        }

        let mut exported_paths = std::collections::HashSet::new();
        for handle in handles {
            let path = handle
                .join()
                .expect("worker thread must not panic")
                .expect("parallel export must succeed");
            assert!(path.is_file(), "exported file must exist: {}", path.display());
            assert!(
                exported_paths.insert(path.clone()),
                "duplicate path returned by parallel workers: {}",
                path.display()
            );
        }
        assert_eq!(exported_paths.len(), 4);

        // Vérifier qu'aucun fichier temporaire résiduel ne traîne dans le dossier d'export
        for entry in fs::read_dir(&export_dir).expect("read export dir").flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            assert!(
                !name.starts_with(".tagcrate_") && !name.ends_with(".tmp"),
                "leftover temp file found: {name}"
            );
        }

        let _ = fs::remove_dir_all(&base_dir);
    }

    #[test]
    fn e2e_multi_profile_and_five_formats_real_ffmpeg_and_ffprobe_verification() {
        let Some(ffmpeg_bin) = ffmpeg::resolve_ffmpeg_binary() else {
            return;
        };

        let ffprobe_bin = {
            let sibling = ffmpeg_bin.with_file_name(if cfg!(windows) {
                "ffprobe.exe"
            } else {
                "ffprobe"
            });
            if sibling.is_file() {
                sibling
            } else {
                PathBuf::from(if cfg!(windows) { "ffprobe.exe" } else { "ffprobe" })
            }
        };

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock error")
            .as_nanos();
        let base_dir = std::env::temp_dir().join(format!(
            "tagcrate_e2e_verify_{}_{}",
            std::process::id(),
            nanos
        ));
        let source_dir = base_dir.join("sources");
        let export_root = base_dir.join("exports");
        fs::create_dir_all(&source_dir).expect("create sources dir");

        // 1. Générer 3 fichiers audio synthétiques réels (MP3, FLAC, M4A) avec accents/espaces + 1 pochette 800x600
        let mp3_src = source_dir.join("Été à Paris - Café (Test).mp3");
        let flac_src = source_dir.join("Été à Paris - Lumières (Test).flac");
        let m4a_src = source_dir.join("Été à Paris - Soleil (Test).m4a");
        let art_src = source_dir.join("cover_test.png");

        let gen_mp3 = crate::process_util::std_command(&ffmpeg_bin)
            .args([
                "-y", "-v", "error", "-f", "lavfi", "-i",
                "sine=frequency=440:sample_rate=44100:duration=2",
                "-ac", "2", "-c:a", "libmp3lame", "-b:a", "192k",
            ])
            .arg(&mp3_src)
            .status()
            .expect("generate mp3");
        assert!(gen_mp3.success(), "ffmpeg synthetic mp3 failed");

        let gen_flac = crate::process_util::std_command(&ffmpeg_bin)
            .args([
                "-y", "-v", "error", "-f", "lavfi", "-i",
                "sine=frequency=523:sample_rate=44100:duration=2",
                "-ac", "2", "-c:a", "flac",
            ])
            .arg(&flac_src)
            .status()
            .expect("generate flac");
        assert!(gen_flac.success(), "ffmpeg synthetic flac failed");

        let gen_m4a = crate::process_util::std_command(&ffmpeg_bin)
            .args([
                "-y", "-v", "error", "-f", "lavfi", "-i",
                "sine=frequency=659:sample_rate=44100:duration=2",
                "-ac", "2", "-c:a", "aac", "-b:a", "192k",
            ])
            .arg(&m4a_src)
            .status()
            .expect("generate m4a");
        assert!(gen_m4a.success(), "ffmpeg synthetic m4a failed");

        let gen_art = crate::process_util::std_command(&ffmpeg_bin)
            .args([
                "-y", "-v", "error", "-f", "lavfi", "-i",
                "color=c=#1e90ff:s=1400x1200", "-frames:v", "1",
            ])
            .arg(&art_src)
            .status()
            .expect("generate artwork");
        assert!(gen_art.success(), "ffmpeg synthetic png failed");

        let artwork = tagger::load_local_artwork(&art_src).expect("load test artwork");

        let meta = TrackMetadata {
            title: "Étoile d'Été".to_string(),
            artist: "Céline & Co".to_string(),
            album_artist: "Céline & Co".to_string(),
            album: "Nuits Électriques".to_string(),
            track_number: Some(3),
            track_total: Some(10),
            disc_number: Some(1),
            disc_total: Some(1),
            year: Some(2026),
            genre: Some("Electronic".to_string()),
            artwork_url: None,
            is_compilation: false,
            source: Some(MetadataSource::Manual),
            lyrics: Some("Sous les étoiles de Paris".to_string()),
            synced_lyrics: Some("[00:00.50] Sous les étoiles de Paris".to_string()),
            bpm: Some(124),
            initial_key: Some("8A".to_string()),
        };

        // Helper d'inspection ffprobe réelle
        let probe_json = |path: &Path| -> serde_json::Value {
            let out = crate::process_util::std_command(&ffprobe_bin)
                .args([
                    "-v", "error", "-print_format", "json", "-show_format", "-show_streams",
                ])
                .arg(path)
                .output()
                .expect("run ffprobe");
            assert!(
                out.status.success(),
                "ffprobe failed for {}: {}",
                path.display(),
                String::from_utf8_lossy(&out.stderr)
            );
            serde_json::from_slice(&out.stdout).expect("parse ffprobe json")
        };

        // 2. Exports successifs multi-profils & multi-formats SANS réinitialisation
        let cases: Vec<(&str, &Path, HardwareProfile, ExportFormatMode, AudioNormalizationMode, &str, &str)> = vec![
            ("std_orig_mp3", &mp3_src, HardwareProfile::Standard, ExportFormatMode::Passthrough, AudioNormalizationMode::Off, "mp3", "mp3"),
            ("std_orig_flac", &flac_src, HardwareProfile::Standard, ExportFormatMode::Passthrough, AudioNormalizationMode::ReplayGain, "flac", "flac"),
            ("std_orig_m4a", &m4a_src, HardwareProfile::Standard, ExportFormatMode::Passthrough, AudioNormalizationMode::Off, "m4a", "aac"),
            ("std_mp3_320", &flac_src, HardwareProfile::Standard, ExportFormatMode::ForceMp3, AudioNormalizationMode::Off, "mp3", "mp3"),
            ("std_mp3_192", &flac_src, HardwareProfile::Standard, ExportFormatMode::Mp3192, AudioNormalizationMode::Off, "mp3", "mp3"),
            ("std_mp3_128", &flac_src, HardwareProfile::Standard, ExportFormatMode::Mp3128, AudioNormalizationMode::Off, "mp3", "mp3"),
            ("std_aac_256", &flac_src, HardwareProfile::Standard, ExportFormatMode::Aac256, AudioNormalizationMode::Off, "m4a", "aac"),
            ("ipod_from_flac", &flac_src, HardwareProfile::Ipod, ExportFormatMode::Passthrough, AudioNormalizationMode::ReplayGain, "mp3", "mp3"),
            ("ipod_aac_256", &flac_src, HardwareProfile::Ipod, ExportFormatMode::Aac256, AudioNormalizationMode::Off, "m4a", "aac"),
            ("psp_from_m4a", &m4a_src, HardwareProfile::Psp, ExportFormatMode::Passthrough, AudioNormalizationMode::ReplayGain, "mp3", "mp3"),
            ("psp_mp3_192", &mp3_src, HardwareProfile::Psp, ExportFormatMode::Mp3192, AudioNormalizationMode::Off, "mp3", "mp3"),
        ];

        for (label, src, profile, fmt_mode, norm_mode, expected_ext, expected_codec) in cases {
            let sub_out = export_root.join(label);
            let exported = export_single_track_with_options(
                src,
                &sub_out,
                ExportMode::Flat,
                fmt_mode,
                profile.clone(),
                norm_mode,
                KeyFormat::Camelot,
                &meta,
                Some(&artwork),
            )
            .unwrap_or_else(|e| panic!("export failed for {label}: {e}"));

            assert_eq!(
                exported.extension().and_then(|e| e.to_str()),
                Some(expected_ext),
                "wrong extension for {label}"
            );

            // Vérification ffprobe : codec audio, durée (~2s) et intégrité conteneur
            let info = probe_json(&exported);
            let streams = info["streams"].as_array().expect("streams array");
            let audio_stream = streams
                .iter()
                .find(|s| s["codec_type"].as_str() == Some("audio"))
                .unwrap_or_else(|| panic!("no audio stream in {label}"));
            assert_eq!(
                audio_stream["codec_name"].as_str(),
                Some(expected_codec),
                "codec mismatch for {label}"
            );
            let duration: f64 = info["format"]["duration"]
                .as_str()
                .and_then(|d| d.parse().ok())
                .unwrap_or(0.0);
            let bit_rate_kbps: u64 = audio_stream["bit_rate"]
                .as_str()
                .or_else(|| info["format"]["bit_rate"].as_str())
                .and_then(|b| b.parse::<u64>().ok())
                .map(|b| b / 1000)
                .unwrap_or(0);
            let art_dims = streams
                .iter()
                .find(|s| s["codec_type"].as_str() == Some("video"))
                .map(|v| format!("{}x{}", v["width"].as_u64().unwrap_or(0), v["height"].as_u64().unwrap_or(0)))
                .unwrap_or_else(|| "embedded".to_string());
            let id3_ver = if expected_ext == "mp3" {
                let raw = fs::read(&exported).expect("read exported mp3");
                if raw.starts_with(b"ID3\x03\x00") {
                    "ID3v2.3"
                } else if raw.starts_with(b"ID3\x04\x00") {
                    "ID3v2.4"
                } else {
                    "ID3"
                }
            } else if expected_ext == "m4a" {
                "MP4/ilst"
            } else {
                "Vorbis"
            };
            println!(
                "[FFPROBE] {label:15} | ext=.{expected_ext:<4} | codec={expected_codec:<4} | bitrate={bit_rate_kbps:>4}k | dur={duration:.2}s | art={art_dims:<9} | tags={id3_ver}"
            );
            assert!(
                (1.5..=2.5).contains(&duration),
                "unexpected duration {duration}s for {label}"
            );

            // Vérification lofty : tags & pochette JPEG baseline
            let tagged = Probe::open(&exported)
                .unwrap()
                .guess_file_type()
                .unwrap()
                .read()
                .unwrap();
            let tag = tagged.primary_tag().expect("primary tag expected");
            assert!(tag.title().is_some(), "missing title for {label}");
            assert!(tag.artist().is_some(), "missing artist for {label}");
            assert!(tag.album().is_some(), "missing album for {label}");
            assert_eq!(tag.pictures().len(), 1, "strictly 1 APIC expected for {label}");
            let pic = tag.pictures().first().expect("embedded artwork expected");
            if expected_ext != "m4a" {
                // Les atomes MP4 `covr` ne portent pas de champ PictureType (lofty les relit en Other).
                assert_eq!(
                    pic.pic_type(),
                    lofty::picture::PictureType::CoverFront,
                    "CoverFront expected for {label}"
                );
            }
            assert!(
                ffmpeg::is_baseline_jpeg(pic.data()),
                "artwork must be baseline JPEG for {label}"
            );

            // Vérifications dimensions pochette : 1000x1000 en Standard, 500x500 en iPod/PSP
            if let Some(video_stream) = streams
                .iter()
                .find(|s| s["codec_type"].as_str() == Some("video"))
            {
                let w = video_stream["width"].as_u64().unwrap_or(0);
                let h = video_stream["height"].as_u64().unwrap_or(0);
                let expected_px = match profile {
                    HardwareProfile::Standard => 1000,
                    HardwareProfile::Ipod | HardwareProfile::Psp => 500,
                };
                assert_eq!(
                    (w, h),
                    (expected_px, expected_px),
                    "expected {expected_px}x{expected_px} artwork for {label}, got {w}x{h}"
                );
            }

            // Vérifications matérielles strictes iPod / PSP (ID3v2.3 + TXXX UTF-16 BOM)
            if matches!(profile, HardwareProfile::Ipod | HardwareProfile::Psp)
                && expected_ext == "mp3"
            {
                let raw = fs::read(&exported).expect("read exported mp3");
                assert_eq!(&raw[0..5], b"ID3\x03\x00", "ID3v2.3 expected for {label}");
                if norm_mode == AudioNormalizationMode::ReplayGain {
                    let txxx_pos = raw.windows(4).position(|w| w == b"TXXX");
                    let pos = txxx_pos.unwrap_or_else(|| panic!("TXXX missing in {label}"));
                    assert_eq!(raw[pos + 10], 0x01, "TXXX UTF-16 BOM (0x01) expected in {label}");
                }
            }

            // Vérifier qu'aucun fichier temporaire ne traîne
            for entry in fs::read_dir(&sub_out).expect("read sub_out").flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                assert!(
                    !name.starts_with(".tagcrate_") && !name.ends_with(".tmp"),
                    "leftover temp file {name} in {label}"
                );
            }
        }

        let _ = fs::remove_dir_all(&base_dir);
    }

    #[test]
    fn e2e_phase1_nomenclature_and_artwork_1000_500_no_upscale() {
        let Some(ffmpeg_bin) = ffmpeg::resolve_ffmpeg_binary() else {
            return;
        };

        let ffprobe_bin = {
            let sibling = ffmpeg_bin.with_file_name(if cfg!(windows) {
                "ffprobe.exe"
            } else {
                "ffprobe"
            });
            if sibling.is_file() {
                sibling
            } else {
                PathBuf::from(if cfg!(windows) { "ffprobe.exe" } else { "ffprobe" })
            }
        };

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock error")
            .as_nanos();
        let base_dir = std::env::temp_dir().join(format!(
            "tagcrate_phase1_e2e_{}_{}",
            std::process::id(),
            nanos
        ));
        let source_dir = base_dir.join("sources");
        let export_root = base_dir.join("exports");
        fs::create_dir_all(&source_dir).expect("create sources dir");

        let mp3_src = source_dir.join("source_track.mp3");
        let m4a_src = source_dir.join("source_comp.m4a");
        let art_hd_path = source_dir.join("cover_1400x1200.png");
        let art_small_path = source_dir.join("cover_400x400.png");

        assert!(
            crate::process_util::std_command(&ffmpeg_bin)
                .args([
                    "-y", "-v", "error", "-f", "lavfi", "-i",
                    "sine=frequency=440:sample_rate=44100:duration=2",
                    "-ac", "2", "-c:a", "libmp3lame", "-b:a", "192k",
                ])
                .arg(&mp3_src)
                .status()
                .expect("gen mp3")
                .success()
        );
        assert!(
            crate::process_util::std_command(&ffmpeg_bin)
                .args([
                    "-y", "-v", "error", "-f", "lavfi", "-i",
                    "sine=frequency=523:sample_rate=44100:duration=2",
                    "-ac", "2", "-c:a", "aac", "-b:a", "192k",
                ])
                .arg(&m4a_src)
                .status()
                .expect("gen m4a")
                .success()
        );
        assert!(
            crate::process_util::std_command(&ffmpeg_bin)
                .args([
                    "-y", "-v", "error", "-f", "lavfi", "-i",
                    "color=c=#ff3366:s=1400x1200", "-frames:v", "1",
                ])
                .arg(&art_hd_path)
                .status()
                .expect("gen 1400x1200 png")
                .success()
        );
        assert!(
            crate::process_util::std_command(&ffmpeg_bin)
                .args([
                    "-y", "-v", "error", "-f", "lavfi", "-i",
                    "color=c=#33cc99:s=400x400", "-frames:v", "1",
                ])
                .arg(&art_small_path)
                .status()
                .expect("gen 400x400 png")
                .success()
        );

        let art_hd = tagger::load_local_artwork(&art_hd_path).expect("load hd art");
        let art_small = tagger::load_local_artwork(&art_small_path).expect("load small art");

        let probe_video_dims = |path: &Path| -> (u64, u64) {
            let out = crate::process_util::std_command(&ffprobe_bin)
                .args(["-v", "error", "-print_format", "json", "-show_streams"])
                .arg(path)
                .output()
                .expect("run ffprobe");
            assert!(out.status.success());
            let json: serde_json::Value =
                serde_json::from_slice(&out.stdout).expect("parse ffprobe json");
            let video = json["streams"]
                .as_array()
                .expect("streams")
                .iter()
                .find(|s| s["codec_type"].as_str() == Some("video"))
                .expect("video stream expected");
            (
                video["width"].as_u64().unwrap_or(0),
                video["height"].as_u64().unwrap_or(0),
            )
        };

        // Cas 1 : Métadonnées brutes non normalisées (feat dans TPE1, album vide, album_artist vide)
        let raw_meta = TrackMetadata {
            title: "Unholy (Piano Version)".to_string(),
            artist: "Kim Petras ft. Azealia Banks".to_string(),
            album_artist: String::new(),
            album: String::new(),
            track_number: Some(1),
            track_total: Some(1),
            disc_number: None,
            disc_total: None,
            year: Some(2024),
            genre: Some("Pop".to_string()),
            artwork_url: None,
            is_compilation: false,
            source: Some(MetadataSource::Manual),
            lyrics: None,
            synced_lyrics: None,
            bpm: None,
            initial_key: None,
        };

        // 1a. Standard + 1400x1200 -> 1000x1000 JPEG Baseline + 1 APIC + tags normalisés Phase 1
        let std_out = export_single_track_with_options(
            &mp3_src,
            &export_root.join("std_hd"),
            ExportMode::Flat,
            ExportFormatMode::Passthrough,
            HardwareProfile::Standard,
            AudioNormalizationMode::Off,
            KeyFormat::Camelot,
            &raw_meta,
            Some(&art_hd),
        )
        .expect("standard hd export");

        let std_dims = probe_video_dims(&std_out);
        assert_eq!(std_dims, (1000, 1000), "Standard must output 1000x1000");
        let std_tagged = Probe::open(&std_out).unwrap().guess_file_type().unwrap().read().unwrap();
        let std_tag = std_tagged.primary_tag().unwrap();
        assert_eq!(std_tag.artist().as_deref(), Some("Kim Petras"));
        assert_eq!(std_tag.get_string(ItemKey::AlbumArtist), Some("Kim Petras"));
        assert_eq!(
            std_tag.title().as_deref(),
            Some("Unholy (feat. Azealia Banks) (Piano Version)")
        );
        assert_eq!(
            std_tag.album().as_deref(),
            Some("Unholy (Piano Version) - Single")
        );
        assert_eq!(std_tag.pictures().len(), 1);
        assert_eq!(
            std_tag.pictures()[0].pic_type(),
            lofty::picture::PictureType::CoverFront
        );
        assert!(ffmpeg::is_baseline_jpeg(std_tag.pictures()[0].data()));
        println!(
            "[PHASE1-E2E] Standard  | art={}x{} | APIC={} | TPE1={:?} | TPE2={:?} | TIT2={:?} | TALB={:?}",
            std_dims.0,
            std_dims.1,
            std_tag.pictures().len(),
            std_tag.artist().as_deref().unwrap_or(""),
            std_tag.get_string(ItemKey::AlbumArtist).unwrap_or(""),
            std_tag.title().as_deref().unwrap_or(""),
            std_tag.album().as_deref().unwrap_or("")
        );

        // 1b. iPod & PSP + 1400x1200 -> 500x500 JPEG Baseline + 1 APIC + ID3v2.3 + TXXX UTF-16 BOM
        for (label, profile) in [("iPod", HardwareProfile::Ipod), ("PSP", HardwareProfile::Psp)] {
            let out = export_single_track_with_options(
                &mp3_src,
                &export_root.join(label),
                ExportMode::Flat,
                ExportFormatMode::Passthrough,
                profile,
                AudioNormalizationMode::ReplayGain,
                KeyFormat::Camelot,
                &raw_meta,
                Some(&art_hd),
            )
            .expect("retro export");

            let dims = probe_video_dims(&out);
            assert_eq!(dims, (500, 500), "{label} must output 500x500");
            let raw_bytes = fs::read(&out).expect("read retro mp3");
            assert_eq!(&raw_bytes[0..5], b"ID3\x03\x00", "{label} must be ID3v2.3");
            let txxx_pos = raw_bytes
                .windows(4)
                .position(|w| w == b"TXXX")
                .expect("TXXX expected");
            assert_eq!(raw_bytes[txxx_pos + 10], 0x01, "{label} TXXX must be UTF-16 BOM");

            let tagged = Probe::open(&out).unwrap().guess_file_type().unwrap().read().unwrap();
            let tag = tagged.primary_tag().unwrap();
            assert_eq!(tag.pictures().len(), 1);
            assert!(ffmpeg::is_baseline_jpeg(tag.pictures()[0].data()));
            assert_eq!(tag.artist().as_deref(), Some("Kim Petras"));
            assert_eq!(tag.get_string(ItemKey::AlbumArtist), Some("Kim Petras"));
            println!(
                "[PHASE1-E2E] {:<9} | art={}x{} | APIC={} | ID3v2.3=OK | TXXX=UTF16-BOM",
                label,
                dims.0,
                dims.1,
                tag.pictures().len()
            );
        }

        // 2. Source 400x400 -> JAMAIS upscalée (reste 400x400 en Standard, JPEG Baseline)
        let small_out = export_single_track_with_options(
            &mp3_src,
            &export_root.join("std_400"),
            ExportMode::Flat,
            ExportFormatMode::Passthrough,
            HardwareProfile::Standard,
            AudioNormalizationMode::Off,
            KeyFormat::Camelot,
            &raw_meta,
            Some(&art_small),
        )
        .expect("small art export");
        let small_dims = probe_video_dims(&small_out);
        assert_eq!(
            small_dims,
            (400, 400),
            "400x400 source must NEVER be upscaled"
        );
        let small_tagged = Probe::open(&small_out).unwrap().guess_file_type().unwrap().read().unwrap();
        let small_tag = small_tagged.primary_tag().unwrap();
        assert_eq!(small_tag.pictures().len(), 1);
        assert!(ffmpeg::is_baseline_jpeg(small_tag.pictures()[0].data()));
        println!(
            "[PHASE1-E2E] NoUpscale | art={}x{} | APIC={} | baseline_jpeg=true",
            small_dims.0,
            small_dims.1,
            small_tag.pictures().len()
        );

        // 3. Compilation (MP3 TCMP=1 et M4A cpil=1) + TPE2 = Various Artists
        let comp_meta = TrackMetadata {
            title: "Nightcall".to_string(),
            artist: "Kavinsky".to_string(),
            album_artist: String::new(),
            album: "Drive (Original Motion Picture Soundtrack)".to_string(),
            track_number: Some(1),
            track_total: Some(19),
            disc_number: None,
            disc_total: None,
            year: Some(2011),
            genre: Some("Electronic".to_string()),
            artwork_url: None,
            is_compilation: false,
            source: Some(MetadataSource::Manual),
            lyrics: None,
            synced_lyrics: None,
            bpm: None,
            initial_key: None,
        };
        let comp_m4a_out = export_single_track_with_options(
            &m4a_src,
            &export_root.join("comp_m4a"),
            ExportMode::Flat,
            ExportFormatMode::Passthrough,
            HardwareProfile::Standard,
            AudioNormalizationMode::Off,
            KeyFormat::Camelot,
            &comp_meta,
            Some(&art_hd),
        )
        .expect("comp m4a export");
        let comp_tagged = Probe::open(&comp_m4a_out)
            .unwrap()
            .guess_file_type()
            .unwrap()
            .read()
            .unwrap();
        let comp_tag = comp_tagged.primary_tag().unwrap();
        assert_eq!(
            comp_tag.get_string(ItemKey::AlbumArtist),
            Some("Various Artists")
        );
        assert_eq!(comp_tag.get_string(ItemKey::FlagCompilation), Some("1"));
        assert_eq!(comp_tag.pictures().len(), 1);
        assert!(ffmpeg::is_baseline_jpeg(comp_tag.pictures()[0].data()));

        let _ = fs::remove_dir_all(&base_dir);
    }

    #[test]
    fn never_exports_lady_gaga_or_tony_bennett_as_various_artists() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock error")
            .as_nanos();
        let base_dir = std::env::temp_dir().join(format!(
            "tagcrate_no_va_regression_{}_{}",
            std::process::id(),
            nanos
        ));
        let source_dir = base_dir.join("sources");
        let export_dir = base_dir.join("TagCrate_Export");

        let gaga_src =
            create_dirty_mp3_fixture(&source_dir, "01 Do What U Want (Non R. Kelly Version).mp3");
        let gaga_meta = TrackMetadata {
            title: "Do What U Want (Non R. Kelly Version)".to_string(),
            artist: "Lady Gaga".to_string(),
            album_artist: "Lady Gaga".to_string(),
            album: "Best of Lady Gaga".to_string(),
            track_number: Some(1),
            track_total: Some(15),
            disc_number: Some(1),
            disc_total: Some(1),
            year: Some(2013),
            genre: Some("Pop".to_string()),
            artwork_url: None,
            is_compilation: true, // flag parasite d'un rip iTunes
            source: Some(MetadataSource::Manual),
            lyrics: None,
            synced_lyrics: None,
            bpm: None,
            initial_key: None,
        };

        let gaga_out = export_single_track(
            &gaga_src,
            &export_dir,
            ExportMode::Dynamic,
            &gaga_meta,
            None,
        )
        .expect("Lady Gaga export should succeed");
        assert!(
            !gaga_out.to_string_lossy().contains("Various Artists"),
            "Lady Gaga path must never be routed to Various Artists: {}",
            gaga_out.display()
        );
        let gaga_probe = Probe::open(&gaga_out)
            .unwrap()
            .guess_file_type()
            .unwrap()
            .read()
            .unwrap();
        let gaga_tag = gaga_probe.primary_tag().expect("tag expected");
        assert_eq!(gaga_tag.get_string(ItemKey::AlbumArtist), Some("Lady Gaga"));
        assert_eq!(gaga_tag.get_string(ItemKey::FlagCompilation), None);

        let bennett_src =
            create_dirty_mp3_fixture(&source_dir, "01 The Lady Is A Tramp (Ft. Lady Gaga).mp3");
        let bennett_meta = TrackMetadata {
            title: "The Lady Is A Tramp (Ft. Lady Gaga)".to_string(),
            artist: "Tony Bennett".to_string(),
            album_artist: "Tony Bennett & Lady Gaga".to_string(),
            album: "Duets II".to_string(),
            track_number: Some(1),
            track_total: Some(17),
            disc_number: Some(1),
            disc_total: Some(1),
            year: Some(2011),
            genre: Some("Jazz".to_string()),
            artwork_url: None,
            is_compilation: true,
            source: Some(MetadataSource::AppleMusic),
            lyrics: None,
            synced_lyrics: None,
            bpm: None,
            initial_key: None,
        };

        let bennett_out = export_single_track(
            &bennett_src,
            &export_dir,
            ExportMode::Dynamic,
            &bennett_meta,
            None,
        )
        .expect("Tony Bennett export should succeed");
        assert!(
            !bennett_out.to_string_lossy().contains("Various Artists"),
            "Tony Bennett path must never be routed to Various Artists: {}",
            bennett_out.display()
        );
        let bennett_probe = Probe::open(&bennett_out)
            .unwrap()
            .guess_file_type()
            .unwrap()
            .read()
            .unwrap();
        let bennett_tag = bennett_probe.primary_tag().expect("tag expected");
        assert_eq!(
            bennett_tag.get_string(ItemKey::AlbumArtist),
            Some("Tony Bennett")
        );
        assert_eq!(bennett_tag.get_string(ItemKey::FlagCompilation), None);

        let _ = fs::remove_dir_all(&base_dir);
    }

    #[test]
    fn exports_windows_special_char_titles_sanitizing_paths_without_altering_internal_tags() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock error")
            .as_nanos();
        let base_dir = std::env::temp_dir().join(format!("tagcrate_win_chars_test_{nanos}"));
        let source_dir = base_dir.join("source");
        let export_dir = base_dir.join("export");

        let cases = [
            ("A*POP", "Artist A", "A*POP"),
            ("PURE/HONEY", "Beyoncé", "RENAISSANCE"),
            (
                "WOR$T GIRL IN AMERICA / ...",
                "Artist B",
                "WOR$T GIRL IN AMERICA / ...",
            ),
            (
                "Renaissance World Tour: Opening",
                "Beyoncé",
                "Renaissance World Tour: Live",
            ),
            ("Un Coro y Ya :)", "Bad Gyal", "Más Cara"),
            ("The A Team", "Ed Sheeran", "+"),
        ];

        for (idx, (title, artist, album)) in cases.iter().enumerate() {
            let src = create_dirty_mp3_fixture(&source_dir, &format!("track_{idx}.mp3"));
            let meta = TrackMetadata {
                title: (*title).to_string(),
                artist: (*artist).to_string(),
                album_artist: (*artist).to_string(),
                album: (*album).to_string(),
                track_number: Some((idx + 1) as u32),
                track_total: Some(10),
                disc_number: Some(1),
                disc_total: Some(1),
                year: Some(2024),
                genre: Some("Pop".to_string()),
                artwork_url: None,
                is_compilation: false,
                source: Some(MetadataSource::Deezer),
                lyrics: None,
                synced_lyrics: None,
                bpm: None,
                initial_key: None,
            };

            let out = export_single_track(&src, &export_dir, ExportMode::Dynamic, &meta, None)
                .unwrap_or_else(|e| panic!("export failed for {title}: {e}"));
            assert!(out.is_file(), "exported file should exist: {}", out.display());

            // 1. Le chemin relatif (dossiers + nom de fichier) ne contient aucun caractère interdit Windows
            let rel = out.strip_prefix(&export_dir).expect("under export_dir");
            for comp in rel.components() {
                let seg = comp.as_os_str().to_string_lossy();
                assert!(
                    !seg.chars()
                        .any(|c| matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')),
                    "forbidden Windows char in segment {seg:?}"
                );
                assert!(
                    !seg.ends_with('.') && !seg.ends_with(' '),
                    "trailing dot/space in segment {seg:?}"
                );
            }

            // 2. Les tags internes conservent INTACTEMENT les caractères spéciaux originaux
            let reread = Probe::open(&out)
                .unwrap()
                .guess_file_type()
                .unwrap()
                .read()
                .unwrap();
            let tag = reread.primary_tag().expect("primary tag expected");
            assert_eq!(tag.title().as_deref(), Some(*title));
            assert_eq!(tag.album().as_deref(), Some(*album));
            assert_eq!(tag.get_string(ItemKey::AlbumArtist), Some(*artist));
        }

        let _ = fs::remove_dir_all(&base_dir);
    }
}
