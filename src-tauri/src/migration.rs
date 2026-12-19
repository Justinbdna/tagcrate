//! Migration non destructive des données locales de `Tagmaster DJ` (`com.justinbdna.tagmaster-dj`)
//! vers `TagCrate` (`com.justinbdna.tagcrate`).
//!
//! Règles de sécurité :
//! - Strictement non destructive : ne supprime jamais les anciens dossiers/fichiers `Tagmaster DJ`.
//! - N'écrase jamais un fichier déjà présent dans `TagCrate`.
//! - Migre `cache.json`, les binaires gérés (`bin/ffmpeg`, `bin/ffprobe`, `bin/yt-dlp`) et
//!   les éventuelles clés API legacy (`.env`) vers le coffre-fort natif (`keyring`).

use std::fs;
use std::path::{Path, PathBuf};

use tauri::Manager;

pub const LEGACY_APP_IDENTIFIER: &str = "com.justinbdna.tagmaster-dj";
pub const CURRENT_APP_IDENTIFIER: &str = "com.justinbdna.tagcrate";

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct MigrationReport {
    pub copied_cache: bool,
    pub copied_binaries: usize,
    pub migrated_api_keys: usize,
}

/// Résout le dossier legacy `com.justinbdna.tagmaster-dj` à côté du dossier courant `com.justinbdna.tagcrate`.
pub fn resolve_legacy_sibling_dir(current_dir: &Path) -> Option<PathBuf> {
    let parent = current_dir.parent()?;
    let legacy = parent.join(LEGACY_APP_IDENTIFIER);
    if legacy.is_dir() && legacy != current_dir {
        Some(legacy)
    } else {
        None
    }
}

fn copy_file_if_missing(src: &Path, dst: &Path) -> bool {
    if !src.is_file() || dst.exists() {
        return false;
    }
    if let Some(parent) = dst.parent()
        && fs::create_dir_all(parent).is_err()
    {
        return false;
    }
    fs::copy(src, dst).is_ok()
}

/// Copie de manière non destructive `cache.json` et les binaires gérés `bin/*`
/// depuis `legacy_data_dir` vers `target_data_dir` sans jamais écraser l'existant.
pub fn migrate_data_dir_non_destructively(
    legacy_data_dir: &Path,
    target_data_dir: &Path,
) -> MigrationReport {
    let mut report = MigrationReport::default();

    if !legacy_data_dir.is_dir() || legacy_data_dir == target_data_dir {
        return report;
    }

    // 1. Session cache.json
    let legacy_cache = legacy_data_dir.join("cache.json");
    let target_cache = target_data_dir.join("cache.json");
    if copy_file_if_missing(&legacy_cache, &target_cache) {
        report.copied_cache = true;
    }

    // 2. Binaires gérés dans bin/ (ffmpeg, ffprobe, yt-dlp)
    let legacy_bin_dir = legacy_data_dir.join("bin");
    let target_bin_dir = target_data_dir.join("bin");
    if legacy_bin_dir.is_dir() {
        for tool in ["ffmpeg", "ffprobe", "yt-dlp"] {
            let name = crate::deps::platform_binary_name(tool);
            let src = legacy_bin_dir.join(&name);
            let dst = target_bin_dir.join(&name);
            if copy_file_if_missing(&src, &dst) {
                report.copied_binaries += 1;
            }
        }
    }

    report
}

/// Exécute au démarrage la migration non destructive des données locales
/// `Tagmaster DJ` -> `TagCrate` (données applicatives + clés API legacy vers `keyring`).
pub fn migrate_legacy_app_data_on_startup(app: &tauri::AppHandle) -> MigrationReport {
    let mut report = MigrationReport::default();

    if let Ok(target_data_dir) = app.path().app_data_dir()
        && let Some(legacy_data_dir) = resolve_legacy_sibling_dir(&target_data_dir)
    {
        report = migrate_data_dir_non_destructively(&legacy_data_dir, &target_data_dir);
    }

    if let Ok(target_config_dir) = app.path().app_config_dir()
        && let Some(legacy_config_dir) = resolve_legacy_sibling_dir(&target_config_dir)
    {
        let legacy_env = legacy_config_dir.join(".env");
        if legacy_env.is_file() {
            report.migrated_api_keys +=
                crate::api::genius::migrate_legacy_env_keys_to_keyring(&legacy_env);
        }
    }

    // Migration silencieuse d'un éventuel `.env` local de développement vers le coffre-fort natif.
    let local_env = crate::api::genius::resolve_env_file_path(Some(app));
    if local_env.is_file() {
        report.migrated_api_keys +=
            crate::api::genius::migrate_legacy_env_keys_to_keyring(&local_env);
    }

    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn migrates_legacy_tagmaster_data_non_destructively_without_overwriting() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock error")
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "tagcrate_migration_test_{}_{}",
            std::process::id(),
            nanos
        ));
        let legacy = root.join(LEGACY_APP_IDENTIFIER);
        let target = root.join(CURRENT_APP_IDENTIFIER);

        fs::create_dir_all(legacy.join("bin")).expect("create legacy bin");
        fs::write(legacy.join("cache.json"), r#"{"version":1,"tracks":[]}"#)
            .expect("write legacy cache");
        let ytdlp_name = crate::deps::platform_binary_name("yt-dlp");
        let ffmpeg_name = crate::deps::platform_binary_name("ffmpeg");
        fs::write(legacy.join("bin").join(&ytdlp_name), b"legacy-ytdlp")
            .expect("write legacy ytdlp");
        fs::write(legacy.join("bin").join(&ffmpeg_name), b"legacy-ffmpeg")
            .expect("write legacy ffmpeg");

        // Pré-créer un ffmpeg déjà présent côté TagCrate pour vérifier qu'il n'est jamais écrasé.
        fs::create_dir_all(target.join("bin")).expect("create target bin");
        fs::write(target.join("bin").join(&ffmpeg_name), b"new-tagcrate-ffmpeg")
            .expect("write existing tagcrate ffmpeg");

        assert_eq!(
            resolve_legacy_sibling_dir(&target).as_deref(),
            Some(legacy.as_path())
        );

        let report = migrate_data_dir_non_destructively(&legacy, &target);
        assert!(report.copied_cache);
        assert_eq!(report.copied_binaries, 1);

        // Fichiers migrés présents
        assert!(target.join("cache.json").is_file());
        assert_eq!(
            fs::read(target.join("bin").join(&ytdlp_name)).unwrap(),
            b"legacy-ytdlp"
        );
        // Fichier existant strictement préservé
        assert_eq!(
            fs::read(target.join("bin").join(&ffmpeg_name)).unwrap(),
            b"new-tagcrate-ffmpeg"
        );
        // Fichiers legacy strictement intacts (migration non destructive)
        assert!(legacy.join("cache.json").is_file());
        assert!(legacy.join("bin").join(&ytdlp_name).is_file());

        // Idempotence : un second passage ne recopie rien
        let second = migrate_data_dir_non_destructively(&legacy, &target);
        assert!(!second.copied_cache);
        assert_eq!(second.copied_binaries, 0);

        let _ = fs::remove_dir_all(&root);
    }
}
