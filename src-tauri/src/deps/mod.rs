//! Gestionnaire local-first des outils externes (`FFmpeg` / `ffprobe` et `yt-dlp`).
//!
//! - Stocke les binaires gérés par l'application dans `app_data_dir()/bin/`.
//! - Priorité systématique aux binaires gérés (`managed`) avec repli transparent sur le système (`system`).
//! - Téléchargement en streaming avec progression (`deps://progress`), vérification SHA-256 stricte
//!   avant remplacement atomique, extraction ciblée (`ffmpeg` + `ffprobe`) et purge des archives temporaires.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

static DEPS_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

use sha2::{Digest, Sha256};
use tauri::{Emitter, Manager};

use crate::models::{
    BinaryDependencyStatus, DependencyProgressEvent, DependencySource, DependencyUpdateInfo,
    RuntimeDependencyUpdates,
};

pub const DEPS_PROGRESS_EVENT: &str = "deps://progress";

const UPDATE_CHECK_TIMEOUT_SECS: u64 = 4;
const YTDLP_LATEST_RELEASE_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest";
const YTDLP_CHECKSUMS_URL: &str =
    "https://github.com/yt-dlp/yt-dlp/releases/latest/download/SHA2-256SUMS";
const YTDLP_RELEASE_BASE_URL: &str =
    "https://github.com/yt-dlp/yt-dlp/releases/latest/download";

#[cfg(target_os = "windows")]
const FFMPEG_WINDOWS_ZIP_URL: &str =
    "https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip";
#[cfg(target_os = "windows")]
const FFMPEG_WINDOWS_SHA256_URL: &str =
    "https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip.sha256";
#[cfg(target_os = "windows")]
const FFMPEG_WINDOWS_VERSION_URL: &str = "https://www.gyan.dev/ffmpeg/builds/release-version";

#[cfg(target_os = "macos")]
const FFMPEG_MACOS_ORIGIN: &str = "https://ffmpeg.martin-riedl.de";
#[cfg(target_os = "macos")]
const FFMPEG_MACOS_BASE_URL: &str = if cfg!(target_arch = "aarch64") {
    "https://ffmpeg.martin-riedl.de/redirect/latest/macos/arm64/release"
} else {
    "https://ffmpeg.martin-riedl.de/redirect/latest/macos/amd64/release"
};

static MANAGED_BIN_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Enregistre le dossier `app_data_dir()/bin` au démarrage de l'application.
pub fn init_managed_bin_dir(app_data_dir: PathBuf) -> PathBuf {
    let bin_dir = app_data_dir.join("bin");
    let _ = MANAGED_BIN_DIR.set(bin_dir.clone());
    bin_dir
}

/// Retourne le dossier `app_data_dir()/bin` s'il a été initialisé.
pub fn get_managed_bin_dir() -> Option<&'static PathBuf> {
    MANAGED_BIN_DIR.get()
}

/// Résout et crée si nécessaire le dossier `app_data_dir()/bin` depuis un `AppHandle`.
pub fn ensure_managed_bin_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let bin_dir = if let Some(dir) = MANAGED_BIN_DIR.get() {
        dir.clone()
    } else {
        let app_data = app
            .path()
            .app_data_dir()
            .map_err(|err| format!("Impossible de résoudre app_data_dir : {err}"))?;
        init_managed_bin_dir(app_data)
    };

    fs::create_dir_all(&bin_dir).map_err(|err| {
        format!(
            "Impossible de créer le dossier des outils {} : {err}",
            bin_dir.display()
        )
    })?;
    Ok(bin_dir)
}

/// Retourne le nom de fichier exécutable adapté à l'OS courant (`name.exe` sous Windows).
pub fn platform_binary_name(tool: &str) -> String {
    #[cfg(target_os = "windows")]
    {
        if tool.ends_with(".exe") {
            tool.to_string()
        } else {
            format!("{tool}.exe")
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        tool.trim_end_matches(".exe").to_string()
    }
}

/// Chemin attendu d'un binaire géré dans un dossier `bin` donné.
pub fn managed_binary_path_in_dir(bin_dir: &Path, tool: &str) -> PathBuf {
    bin_dir.join(platform_binary_name(tool))
}

/// Résout un binaire avec priorité stricte : `managed` (`app_data_dir()/bin`) > `system`.
pub fn resolve_binary_with_priority<F>(
    managed_dir: Option<&Path>,
    tool: &str,
    system_resolver: F,
) -> Option<(PathBuf, DependencySource)>
where
    F: FnOnce() -> Option<PathBuf>,
{
    if let Some(dir) = managed_dir {
        let managed_path = managed_binary_path_in_dir(dir, tool);
        if managed_path.is_file() {
            return Some((managed_path, DependencySource::Managed));
        }
    }

    system_resolver().map(|path| (path, DependencySource::System))
}

/// Extrait une version courte et lisible depuis la sortie de `ffmpeg -version`.
/// Exemples :
/// - `"ffmpeg version 9.1-https://www.martin-riedl.de Copyright ..."` -> `"9.1"`
/// - `"ffmpeg version 7.1-essentials_build-www.gyan.dev Copyright ..."` -> `"7.1"`
/// - `"ffmpeg version 7.1.1 Copyright (c) 2000-2024 the FFmpeg developers"` -> `"7.1.1"`
pub fn parse_ffmpeg_version(stdout: &str) -> Option<String> {
    let first_line = stdout.lines().find(|line| !line.trim().is_empty())?.trim();
    let after_prefix = first_line
        .strip_prefix("ffmpeg version ")
        .or_else(|| first_line.strip_prefix("FFmpeg version "));

    if let Some(rest) = after_prefix {
        let token = rest.split_whitespace().next().unwrap_or("").trim();
        if !token.is_empty() {
            const BUILD_SUFFIXES: &[&str] = &[
                "-https://",
                "-http://",
                "-www.",
                "-essentials_build",
                "-full_build",
                "-tessus",
                "-static",
            ];
            let cut = BUILD_SUFFIXES
                .iter()
                .filter_map(|suffix| token.find(suffix))
                .min();
            let short = cut.map(|idx| &token[..idx]).unwrap_or(token);
            return Some(short.trim_start_matches('n').to_string());
        }
    }

    Some(first_line.to_string())
}

/// Extrait la version propre depuis la sortie de `yt-dlp --version`.
pub fn parse_ytdlp_version(stdout: &str) -> Option<String> {
    stdout
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_string)
}

fn is_valid_sha256_hex(candidate: &str) -> bool {
    candidate.len() == 64 && candidate.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Extrait un hash SHA-256 (64 caractères hex) depuis un fichier `SHA2-256SUMS` ou `.sha256`.
///
/// - Si `target_filename` est fourni, cherche la ligne correspondant exactement au fichier cible
///   (gère les formats `<hash>  <fichier>`, `<hash> *<fichier>` et `<hash> <chemin>/<fichier>`).
/// - Sinon (fichier `.sha256` mono-entrée), retourne le premier hash hex valide trouvé.
pub fn parse_sha256_from_sums(content: &str, target_filename: Option<&str>) -> Option<String> {
    let target = target_filename.map(|name| name.trim().to_ascii_lowercase());

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        let mut parts = line.split_whitespace();
        let Some(hash_token) = parts.next() else {
            continue;
        };
        if !is_valid_sha256_hex(hash_token) {
            continue;
        }

        if let Some(expected_name) = &target {
            let Some(file_token) = parts.next() else {
                continue;
            };
            let normalized = file_token
                .trim_start_matches('*')
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(file_token)
                .to_ascii_lowercase();
            if normalized == *expected_name {
                return Some(hash_token.to_ascii_lowercase());
            }
        } else {
            return Some(hash_token.to_ascii_lowercase());
        }
    }

    None
}

/// Compare deux empreintes SHA-256 hexadécimales (insensible à la casse).
pub fn verify_sha256_hex(actual_hex: &str, expected_hex: &str) -> Result<(), String> {
    let actual = actual_hex.trim().to_ascii_lowercase();
    let expected = expected_hex.trim().to_ascii_lowercase();

    if !is_valid_sha256_hex(&expected) {
        return Err("Checksum SHA-256 officiel invalide ou vide.".to_string());
    }
    if !is_valid_sha256_hex(&actual) {
        return Err("Checksum SHA-256 calculé invalide.".to_string());
    }

    if actual != expected {
        return Err(format!(
            "Échec de vérification d'intégrité SHA-256 (attendu {expected}, obtenu {actual})."
        ));
    }

    Ok(())
}

/// Calcule l'empreinte SHA-256 hexadécimale d'un fichier local en streaming.
pub fn compute_file_sha256_hex(path: &Path) -> Result<String, String> {
    let mut file =
        File::open(path).map_err(|err| format!("Impossible de lire {} : {err}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buf)
            .map_err(|err| format!("Erreur de lecture SHA-256 : {err}"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    Ok(encode_hex_lower(&hasher.finalize()))
}

fn encode_hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn emit_progress(app: &tauri::AppHandle, tool: &str, stage: &str, percent: u8, message: &str) {
    let _ = app.emit(
        DEPS_PROGRESS_EVENT,
        DependencyProgressEvent {
            tool: tool.to_string(),
            stage: stage.to_string(),
            percent: percent.min(100),
            message: message.to_string(),
        },
    );
}

fn build_http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(format!("TagCrate/{}", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(600))
        .build()
        .map_err(|err| format!("Impossible d'initialiser le client HTTP : {err}"))
}

fn unique_temp_path(dir: &Path, prefix: &str, ext: &str) -> PathBuf {
    let seq = DEPS_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    dir.join(format!(".tmp_{prefix}_{pid}_{seq}_{nanos}.{ext}"))
}

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = fs::metadata(path)
        .map_err(|err| format!("Impossible de lire les permissions : {err}"))?
        .permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms)
        .map_err(|err| format!("Impossible d'appliquer chmod +x : {err}"))
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> Result<(), String> {
    Ok(())
}

/// Remplace un binaire cible de manière sûre (avec sauvegarde temporaire `.bak` sous Windows).
pub fn replace_file_atomically(tmp_path: &Path, dest_path: &Path) -> Result<(), String> {
    make_executable(tmp_path)?;

    #[cfg(not(target_os = "windows"))]
    {
        fs::rename(tmp_path, dest_path).map_err(|err| {
            format!(
                "Impossible d'installer {} : {err}",
                dest_path.display()
            )
        })
    }

    #[cfg(target_os = "windows")]
    {
        if !dest_path.exists() {
            return fs::rename(tmp_path, dest_path).map_err(|err| {
                format!("Impossible d'installer {} : {err}", dest_path.display())
            });
        }

        let backup_path = dest_path.with_extension("bak");
        let _ = fs::remove_file(&backup_path);
        fs::rename(dest_path, &backup_path).map_err(|err| {
            format!(
                "Impossible de remplacer {} (fichier verrouillé ?) : {err}",
                dest_path.display()
            )
        })?;

        match fs::rename(tmp_path, dest_path) {
            Ok(()) => {
                let _ = fs::remove_file(&backup_path);
                Ok(())
            }
            Err(err) => {
                let _ = fs::rename(&backup_path, dest_path);
                Err(format!(
                    "Impossible d'installer {} : {err}",
                    dest_path.display()
                ))
            }
        }
    }
}

/// Télécharge un fichier en streaming sur disque tout en calculant son SHA-256 et en émettant la progression.
async fn download_to_file_with_sha256(
    client: &reqwest::Client,
    url: &str,
    dest_path: &Path,
    app: &tauri::AppHandle,
    tool: &str,
    label: &str,
    progress_range: (u8, u8),
) -> Result<String, String> {
    let (pct_start, pct_end) = progress_range;
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|err| format!("Erreur réseau lors du téléchargement de {label} : {err}"))?;

    if !response.status().is_success() {
        return Err(format!(
            "Échec du téléchargement de {label} (HTTP {}).",
            response.status().as_u16()
        ));
    }

    let total_bytes = response.content_length();
    let mut file = File::create(dest_path)
        .map_err(|err| format!("Impossible de créer le fichier temporaire : {err}"))?;
    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;
    let mut last_emitted = pct_start;

    emit_progress(app, tool, "downloading", pct_start, &format!("Téléchargement de {label}…"));

    let span = u64::from(pct_end.saturating_sub(pct_start));
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|err| format!("Flux interrompu pendant le téléchargement de {label} : {err}"))?
    {
        file.write_all(&chunk)
            .map_err(|err| format!("Erreur d'écriture disque : {err}"))?;
        hasher.update(&chunk);
        downloaded = downloaded.saturating_add(chunk.len() as u64);

        if let Some(total) = total_bytes
            && total > 0
            && span > 0
        {
            let pct = pct_start.saturating_add(((downloaded.saturating_mul(span)) / total) as u8);
            let clamped = pct.min(pct_end);
            if clamped > last_emitted {
                last_emitted = clamped;
                emit_progress(
                    app,
                    tool,
                    "downloading",
                    clamped,
                    &format!("Téléchargement de {label} ({clamped}%)…"),
                );
            }
        }
    }

    file.flush()
        .map_err(|err| format!("Erreur de synchronisation disque : {err}"))?;

    Ok(encode_hex_lower(&hasher.finalize()))
}

/// Extrait uniquement les binaires demandés d'une archive ZIP vers `dest_dir` par remplacement atomique.
pub fn extract_binaries_from_zip(
    archive_path: &Path,
    dest_dir: &Path,
    binary_names: &[&str],
) -> Result<Vec<PathBuf>, String> {
    let file = File::open(archive_path)
        .map_err(|err| format!("Impossible d'ouvrir l'archive ZIP : {err}"))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|err| format!("Archive ZIP invalide ou corrompue : {err}"))?;

    let mut extracted = Vec::new();
    let expected: Vec<String> = binary_names
        .iter()
        .map(|name| name.to_ascii_lowercase())
        .collect();

    for idx in 0..archive.len() {
        let mut entry = archive
            .by_index(idx)
            .map_err(|err| format!("Erreur de lecture d'entrée ZIP : {err}"))?;
        if entry.is_dir() {
            continue;
        }

        let entry_name = entry
            .name()
            .map_err(|err| format!("Nom d'entrée ZIP invalide : {err}"))?
            .into_owned();
        let file_name = entry_name
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(&entry_name);
        let lower_name = file_name.to_ascii_lowercase();

        let Some(matched_idx) = expected.iter().position(|target| target == &lower_name) else {
            continue;
        };

        let target_name = binary_names[matched_idx];
        let tmp_bin = unique_temp_path(dest_dir, target_name, "extract");
        let write_result = (|| -> Result<(), String> {
            let mut out = File::create(&tmp_bin)
                .map_err(|err| format!("Impossible d'extraire {target_name} : {err}"))?;
            std::io::copy(&mut entry, &mut out)
                .map_err(|err| format!("Erreur d'extraction de {target_name} : {err}"))?;
            out.flush()
                .map_err(|err| format!("Erreur de flush pour {target_name} : {err}"))?;
            Ok(())
        })();

        if let Err(err) = write_result {
            let _ = fs::remove_file(&tmp_bin);
            return Err(err);
        }

        let final_path = dest_dir.join(target_name);
        if let Err(err) = replace_file_atomically(&tmp_bin, &final_path) {
            let _ = fs::remove_file(&tmp_bin);
            return Err(err);
        }

        extracted.push(final_path);
    }

    if extracted.len() < binary_names.len() {
        return Err(format!(
            "Archive incomplète : {} binaire(s) trouvé(s) sur {} attendu(s).",
            extracted.len(),
            binary_names.len()
        ));
    }

    Ok(extracted)
}

async fn install_ytdlp(app: &tauri::AppHandle, bin_dir: &Path) -> Result<BinaryDependencyStatus, String> {
    let asset_name = if cfg!(target_os = "windows") {
        "yt-dlp.exe"
    } else if cfg!(target_os = "macos") {
        "yt-dlp_macos"
    } else {
        "yt-dlp_linux"
    };

    let client = build_http_client()?;
    emit_progress(
        app,
        "yt-dlp",
        "downloading",
        2,
        "Récupération de l'empreinte SHA-256 officielle…",
    );

    let sums_text = client
        .get(YTDLP_CHECKSUMS_URL)
        .send()
        .await
        .map_err(|err| format!("Impossible de télécharger SHA2-256SUMS yt-dlp : {err}"))?
        .error_for_status()
        .map_err(|err| format!("SHA2-256SUMS yt-dlp indisponible : {err}"))?
        .text()
        .await
        .map_err(|err| format!("Lecture SHA2-256SUMS impossible : {err}"))?;

    let expected_sha256 = parse_sha256_from_sums(&sums_text, Some(asset_name)).ok_or_else(|| {
        format!("Checksum SHA-256 introuvable pour {asset_name} dans SHA2-256SUMS.")
    })?;

    let download_url = format!("{YTDLP_RELEASE_BASE_URL}/{asset_name}");
    let tmp_file = unique_temp_path(bin_dir, "ytdlp", "download");

    let download_res = download_to_file_with_sha256(
        &client,
        &download_url,
        &tmp_file,
        app,
        "yt-dlp",
        "yt-dlp",
        (5, 90),
    )
    .await;

    let actual_sha256 = match download_res {
        Ok(hash) => hash,
        Err(err) => {
            let _ = fs::remove_file(&tmp_file);
            return Err(err);
        }
    };

    emit_progress(app, "yt-dlp", "verifying", 94, "Vérification SHA-256…");
    if let Err(err) = verify_sha256_hex(&actual_sha256, &expected_sha256) {
        let _ = fs::remove_file(&tmp_file);
        return Err(err);
    }

    let dest_path = managed_binary_path_in_dir(bin_dir, "yt-dlp");
    emit_progress(app, "yt-dlp", "extracting", 97, "Installation de yt-dlp…");
    if let Err(err) = replace_file_atomically(&tmp_file, &dest_path) {
        let _ = fs::remove_file(&tmp_file);
        return Err(err);
    }

    let status = crate::api::ytdlp::check_ytdlp_status();
    emit_progress(app, "yt-dlp", "completed", 100, "yt-dlp prêt");
    Ok(status)
}

#[cfg(target_os = "windows")]
async fn install_ffmpeg(app: &tauri::AppHandle, bin_dir: &Path) -> Result<BinaryDependencyStatus, String> {
    let client = build_http_client()?;
    emit_progress(
        app,
        "ffmpeg",
        "downloading",
        2,
        "Récupération de l'empreinte SHA-256 FFmpeg…",
    );

    let sha_text = client
        .get(FFMPEG_WINDOWS_SHA256_URL)
        .send()
        .await
        .map_err(|err| format!("Impossible de récupérer le checksum FFmpeg : {err}"))?
        .error_for_status()
        .map_err(|err| format!("Checksum FFmpeg indisponible : {err}"))?
        .text()
        .await
        .map_err(|err| format!("Lecture du checksum FFmpeg impossible : {err}"))?;

    let expected_sha256 = parse_sha256_from_sums(&sha_text, None)
        .ok_or_else(|| "Checksum SHA-256 FFmpeg invalide.".to_string())?;

    let tmp_zip = unique_temp_path(bin_dir, "ffmpeg", "zip");
    let download_res = download_to_file_with_sha256(
        &client,
        FFMPEG_WINDOWS_ZIP_URL,
        &tmp_zip,
        app,
        "ffmpeg",
        "FFmpeg",
        (5, 82),
    )
    .await;

    let actual_sha256 = match download_res {
        Ok(hash) => hash,
        Err(err) => {
            let _ = fs::remove_file(&tmp_zip);
            return Err(err);
        }
    };

    emit_progress(app, "ffmpeg", "verifying", 86, "Vérification SHA-256…");
    if let Err(err) = verify_sha256_hex(&actual_sha256, &expected_sha256) {
        let _ = fs::remove_file(&tmp_zip);
        return Err(err);
    }

    emit_progress(
        app,
        "ffmpeg",
        "extracting",
        92,
        "Extraction de ffmpeg.exe et ffprobe.exe…",
    );
    let tmp_zip_clone = tmp_zip.clone();
    let bin_dir_clone = bin_dir.to_path_buf();
    let extract_res = tauri::async_runtime::spawn_blocking(move || {
        extract_binaries_from_zip(&tmp_zip_clone, &bin_dir_clone, &["ffmpeg.exe", "ffprobe.exe"])
    })
    .await
    .map_err(|err| format!("Erreur interne d'extraction ZIP : {err}"))?;

    let _ = fs::remove_file(&tmp_zip);
    extract_res?;

    let status = crate::ffmpeg::check_ffmpeg_dependency_status();
    emit_progress(app, "ffmpeg", "completed", 100, "FFmpeg prêt");
    Ok(status)
}

/// Résout l'URL versionnée finale d'une archive et son URL `.sha256` associée
/// à partir d'un en-tête HTTP `Location` (ex. redirection Martin Riedl macOS).
pub fn resolve_versioned_archive_and_sha256_urls(
    origin: &str,
    location_header: &str,
) -> Result<(String, String), String> {
    let trimmed = location_header.trim();
    if trimmed.is_empty() {
        return Err("En-tête Location vide lors de la résolution de la release FFmpeg.".to_string());
    }

    let zip_url = if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
        trimmed.to_string()
    } else if trimmed.starts_with('/') {
        format!("{}{}", origin.trim_end_matches('/'), trimmed)
    } else {
        format!("{}/{}", origin.trim_end_matches('/'), trimmed)
    };

    let sha_url = format!("{zip_url}.sha256");
    Ok((zip_url, sha_url))
}

#[cfg(target_os = "macos")]
async fn resolve_macos_ffmpeg_component_urls(
    redirect_url: &str,
    name: &str,
) -> Result<(String, String), String> {
    let no_redirect_client = reqwest::Client::builder()
        .user_agent(format!("TagCrate/{}", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|err| format!("Impossible d'initialiser le client HTTP : {err}"))?;

    let response = no_redirect_client
        .get(redirect_url)
        .send()
        .await
        .map_err(|err| format!("Impossible de résoudre l'URL de {name} : {err}"))?;

    if response.status().is_redirection() {
        let location = response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|val| val.to_str().ok())
            .ok_or_else(|| format!("Redirection sans en-tête Location pour {name}."))?;
        return resolve_versioned_archive_and_sha256_urls(FFMPEG_MACOS_ORIGIN, location);
    }

    if response.status().is_success() {
        return resolve_versioned_archive_and_sha256_urls(FFMPEG_MACOS_ORIGIN, redirect_url);
    }

    Err(format!(
        "Impossible de résoudre la dernière release de {name} (HTTP {}).",
        response.status().as_u16()
    ))
}

#[cfg(target_os = "macos")]
async fn install_ffmpeg(app: &tauri::AppHandle, bin_dir: &Path) -> Result<BinaryDependencyStatus, String> {
    let client = build_http_client()?;
    let components = [
        ("ffmpeg", 5u8, 45u8, 48u8, 52u8),
        ("ffprobe", 54u8, 90u8, 93u8, 97u8),
    ];

    for (name, dl_start, dl_end, verify_pct, extract_pct) in components {
        let redirect_url = format!("{FFMPEG_MACOS_BASE_URL}/{name}.zip");
        let (zip_url, sha_url) = resolve_macos_ffmpeg_component_urls(&redirect_url, name).await?;

        let sha_text = client
            .get(&sha_url)
            .send()
            .await
            .map_err(|err| format!("Impossible de récupérer le checksum de {name} : {err}"))?
            .error_for_status()
            .map_err(|err| format!("Checksum de {name} indisponible : {err}"))?
            .text()
            .await
            .map_err(|err| format!("Lecture du checksum de {name} impossible : {err}"))?;

        let archive_filename = format!("{name}.zip");
        let expected_sha256 = parse_sha256_from_sums(&sha_text, Some(&archive_filename))
            .or_else(|| parse_sha256_from_sums(&sha_text, None))
            .ok_or_else(|| format!("Checksum SHA-256 invalide pour {name}."))?;

        let tmp_zip = unique_temp_path(bin_dir, name, "zip");
        let download_res = download_to_file_with_sha256(
            &client,
            &zip_url,
            &tmp_zip,
            app,
            "ffmpeg",
            name,
            (dl_start, dl_end),
        )
        .await;

        let actual_sha256 = match download_res {
            Ok(hash) => hash,
            Err(err) => {
                let _ = fs::remove_file(&tmp_zip);
                return Err(err);
            }
        };

        emit_progress(
            app,
            "ffmpeg",
            "verifying",
            verify_pct,
            &format!("Vérification SHA-256 ({name})…"),
        );
        if let Err(err) = verify_sha256_hex(&actual_sha256, &expected_sha256) {
            let _ = fs::remove_file(&tmp_zip);
            return Err(err);
        }

        emit_progress(
            app,
            "ffmpeg",
            "extracting",
            extract_pct,
            &format!("Extraction de {name}…"),
        );
        let tmp_zip_clone = tmp_zip.clone();
        let bin_dir_clone = bin_dir.to_path_buf();
        let target_name = name;
        let extract_res = tauri::async_runtime::spawn_blocking(move || {
            extract_binaries_from_zip(&tmp_zip_clone, &bin_dir_clone, &[target_name])
        })
        .await
        .map_err(|err| format!("Erreur interne d'extraction ZIP : {err}"))?;

        let _ = fs::remove_file(&tmp_zip);
        extract_res?;
    }

    let status = crate::ffmpeg::check_ffmpeg_dependency_status();
    emit_progress(app, "ffmpeg", "completed", 100, "FFmpeg prêt");
    Ok(status)
}

#[cfg(all(unix, not(target_os = "macos")))]
async fn install_ffmpeg(
    _app: &tauri::AppHandle,
    _bin_dir: &Path,
) -> Result<BinaryDependencyStatus, String> {
    Err("L'installation intégrée de FFmpeg est disponible sous Windows et macOS. Sous Linux, utilisez votre gestionnaire de paquets (ex. sudo apt install ffmpeg).".to_string())
}

/// Installe ou met à jour un outil externe (`ffmpeg` ou `yt-dlp`) dans `app_data_dir()/bin/`.
pub async fn install_or_update_dependency(
    app: &tauri::AppHandle,
    tool: &str,
) -> Result<BinaryDependencyStatus, String> {
    let normalized = tool.trim().to_ascii_lowercase();
    let canonical_tool = match normalized.as_str() {
        "ffmpeg" => "ffmpeg",
        "yt-dlp" | "ytdlp" => "yt-dlp",
        other => return Err(format!("Outil externe non reconnu : {other}")),
    };

    let bin_dir = ensure_managed_bin_dir(app)?;
    let result = match canonical_tool {
        "ffmpeg" => install_ffmpeg(app, &bin_dir).await,
        "yt-dlp" => install_ytdlp(app, &bin_dir).await,
        _ => unreachable!(),
    };

    if let Err(err) = &result {
        emit_progress(app, canonical_tool, "error", 0, err);
    }

    result
}

/// Extrait le numéro de version d'un tag GitHub `.../releases/tag/2026.11.23`.
pub fn parse_ytdlp_tag_from_redirect(location: &str) -> Option<String> {
    let tag = location.trim().rsplit('/').next()?.trim();
    let cleaned = tag.trim_start_matches(['v', 'V']);
    if cleaned.is_empty() || !cleaned.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    Some(cleaned.to_string())
}

/// Extrait la version depuis un chemin de redirection Martin Riedl
/// (ex. `/download/macos/arm64/1795207104_9.1/ffmpeg.zip` → `"9.1"`).
pub fn parse_martin_riedl_version_from_location(location: &str) -> Option<String> {
    for segment in location.trim().split('/') {
        if let Some((prefix, ver)) = segment.split_once('_')
            && !prefix.is_empty()
            && prefix.bytes().all(|b| b.is_ascii_digit())
            && !ver.is_empty()
            && ver.chars().next().is_some_and(|c| c.is_ascii_digit())
        {
            return Some(ver.trim().to_string());
        }
    }
    None
}

fn parse_numeric_version_parts(raw: &str) -> Option<Vec<u64>> {
    let trimmed = raw
        .trim()
        .trim_start_matches(['v', 'V', 'n', 'N']);
    // Ignore les suffixes de build après '-' ou '+' (ex. `9.1-essentials_build`, `7.1.1+git`)
    let core = trimmed.split(['-', '+', ' ']).next().unwrap_or("").trim();
    if core.is_empty() {
        return None;
    }

    let mut parts = Vec::new();
    for seg in core.split('.') {
        if seg.is_empty() || !seg.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        parts.push(seg.parse::<u64>().ok()?);
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts)
    }
}

/// Retourne `true` uniquement si `latest` est strictement supérieure à `installed`.
pub fn is_remote_version_newer(installed: Option<&str>, latest: Option<&str>) -> bool {
    let (Some(inst_raw), Some(lat_raw)) = (installed, latest) else {
        return false;
    };

    match (
        parse_numeric_version_parts(inst_raw),
        parse_numeric_version_parts(lat_raw),
    ) {
        (Some(a), Some(b)) => {
            let max_len = a.len().max(b.len());
            for i in 0..max_len {
                let va = *a.get(i).unwrap_or(&0);
                let vb = *b.get(i).unwrap_or(&0);
                if vb > va {
                    return true;
                }
                if vb < va {
                    return false;
                }
            }
            false
        }
        _ => false,
    }
}

fn build_update_check_client() -> Option<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(format!("TagCrate/{}", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(UPDATE_CHECK_TIMEOUT_SECS))
        .timeout(Duration::from_secs(UPDATE_CHECK_TIMEOUT_SECS))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .ok()
}

async fn fetch_latest_ytdlp_version(client: &reqwest::Client) -> Option<String> {
    let resp = client.get(YTDLP_LATEST_RELEASE_URL).send().await.ok()?;
    if resp.status().is_redirection() {
        let loc = resp.headers().get(reqwest::header::LOCATION)?.to_str().ok()?;
        return parse_ytdlp_tag_from_redirect(loc);
    }
    None
}

#[cfg(target_os = "windows")]
async fn fetch_latest_ffmpeg_version(client: &reqwest::Client) -> Option<String> {
    let resp = client.get(FFMPEG_WINDOWS_VERSION_URL).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let text = resp.text().await.ok()?;
    let trimmed = text.lines().next()?.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

#[cfg(target_os = "macos")]
async fn fetch_latest_ffmpeg_version(client: &reqwest::Client) -> Option<String> {
    let redirect_url = format!("{FFMPEG_MACOS_BASE_URL}/ffmpeg.zip");
    let resp = client.get(&redirect_url).send().await.ok()?;
    if resp.status().is_redirection() {
        let loc = resp.headers().get(reqwest::header::LOCATION)?.to_str().ok()?;
        return parse_martin_riedl_version_from_location(loc);
    }
    None
}

#[cfg(all(unix, not(target_os = "macos")))]
async fn fetch_latest_ffmpeg_version(_client: &reqwest::Client) -> Option<String> {
    None
}

/// Calcule l'état de mise à jour d'un outil à partir du statut actif (`managed` prioritaire sur `system`)
/// et de la dernière release distante.
pub fn compute_dependency_update_info(
    tool: &str,
    active_status: &BinaryDependencyStatus,
    latest_version: Option<String>,
) -> DependencyUpdateInfo {
    let installed_version = if active_status.available {
        active_status.version.clone()
    } else {
        None
    };
    let update_available = active_status.available
        && is_remote_version_newer(installed_version.as_deref(), latest_version.as_deref());

    DependencyUpdateInfo {
        tool: tool.to_string(),
        installed_version,
        latest_version,
        update_available,
    }
}

/// Vérifie silencieusement (timeout 4 s, fallback silencieux si hors-ligne) si une version
/// plus récente de `FFmpeg` ou `yt-dlp` est disponible par rapport à la version active
/// (`managed` prioritaire sur `system`).
pub async fn check_dependency_updates(app: Option<&tauri::AppHandle>) -> RuntimeDependencyUpdates {
    if let Some(handle) = app
        && let Ok(app_data_dir) = handle.path().app_data_dir()
    {
        init_managed_bin_dir(app_data_dir);
    }

    let (ffmpeg_status, ytdlp_status) = tauri::async_runtime::spawn_blocking(|| {
        let ff = crate::ffmpeg::check_ffmpeg_dependency_status();
        let yt = crate::api::ytdlp::check_ytdlp_status();
        (ff, yt)
    })
    .await
    .unwrap_or_else(|_| {
        (
            BinaryDependencyStatus {
                name: "ffmpeg".to_string(),
                available: false,
                source: DependencySource::Missing,
                version: None,
                binary_path: None,
            },
            BinaryDependencyStatus {
                name: "yt-dlp".to_string(),
                available: false,
                source: DependencySource::Missing,
                version: None,
                binary_path: None,
            },
        )
    });

    let (ffmpeg_latest, ytdlp_latest) = match build_update_check_client() {
        Some(client) => tokio::join!(
            fetch_latest_ffmpeg_version(&client),
            fetch_latest_ytdlp_version(&client)
        ),
        None => (None, None),
    };

    RuntimeDependencyUpdates {
        ffmpeg: compute_dependency_update_info("ffmpeg", &ffmpeg_status, ffmpeg_latest),
        ytdlp: compute_dependency_update_info("yt-dlp", &ytdlp_status, ytdlp_latest),
    }
}

/// Supprime uniquement les binaires gérés d'un outil dans `bin_dir` (sans jamais toucher au système).
pub fn remove_managed_dependency_in_dir(bin_dir: &Path, tool: &str) -> Result<usize, String> {
    let targets: &[&str] = match tool.trim().to_ascii_lowercase().as_str() {
        "ffmpeg" => &["ffmpeg", "ffprobe"],
        "yt-dlp" | "ytdlp" => &["yt-dlp"],
        other => return Err(format!("Outil externe non reconnu : {other}")),
    };

    let mut removed = 0usize;
    for name in targets {
        let path = managed_binary_path_in_dir(bin_dir, name);
        if path.is_file() {
            fs::remove_file(&path).map_err(|err| {
                format!(
                    "Impossible de supprimer le binaire géré {} : {err}",
                    path.display()
                )
            })?;
            removed += 1;
        }
    }
    Ok(removed)
}

/// Supprime les binaires gérés d'un outil dans `app_data_dir()/bin/` et retourne son nouvel état
/// (bascule immédiatement vers `system` si un binaire système est présent, sinon `missing`).
pub fn remove_managed_dependency(
    app: &tauri::AppHandle,
    tool: &str,
) -> Result<BinaryDependencyStatus, String> {
    let normalized = tool.trim().to_ascii_lowercase();
    let canonical = match normalized.as_str() {
        "ffmpeg" => "ffmpeg",
        "yt-dlp" | "ytdlp" => "yt-dlp",
        other => return Err(format!("Outil externe non reconnu : {other}")),
    };

    let bin_dir = ensure_managed_bin_dir(app)?;
    let _ = remove_managed_dependency_in_dir(&bin_dir, canonical)?;

    Ok(match canonical {
        "ffmpeg" => crate::ffmpeg::check_ffmpeg_dependency_status(),
        "yt-dlp" => crate::api::ytdlp::check_ytdlp_status(),
        _ => unreachable!(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prioritizes_managed_binary_over_system_fallback() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp_dir = std::env::temp_dir().join(format!(
            "tagcrate_deps_priority_{}_{}",
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&temp_dir).expect("create temp managed dir");

        // 1. Aucun binaire géré -> repli sur le binaire système
        let fallback = resolve_binary_with_priority(Some(&temp_dir), "ffmpeg", || {
            Some(PathBuf::from("/usr/local/bin/ffmpeg"))
        });
        assert_eq!(
            fallback,
            Some((PathBuf::from("/usr/local/bin/ffmpeg"), DependencySource::System))
        );

        // 2. Binaire géré présent -> priorité stricte `Managed`
        let managed_file = managed_binary_path_in_dir(&temp_dir, "ffmpeg");
        fs::write(&managed_file, b"fake-binary").expect("create managed binary");

        let resolved = resolve_binary_with_priority(Some(&temp_dir), "ffmpeg", || {
            Some(PathBuf::from("/usr/local/bin/ffmpeg"))
        });
        assert_eq!(resolved, Some((managed_file, DependencySource::Managed)));

        // 3. Aucun binaire géré ni système -> None
        let missing = resolve_binary_with_priority(Some(&temp_dir), "yt-dlp", || None);
        assert_eq!(missing, None);

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn parses_and_verifies_sha256_checksums_valid_and_invalid() {
        let valid_hash = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        let other_hash = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let sums = format!(
            "# official checksums\n{other_hash}  yt-dlp_linux\n{valid_hash}  yt-dlp.exe\n{other_hash} *yt-dlp_macos\n"
        );

        assert_eq!(
            parse_sha256_from_sums(&sums, Some("yt-dlp.exe")).as_deref(),
            Some(valid_hash)
        );
        assert_eq!(
            parse_sha256_from_sums(&sums, Some("yt-dlp_macos")).as_deref(),
            Some(other_hash)
        );
        assert_eq!(parse_sha256_from_sums(&sums, Some("missing.exe")), None);
        assert_eq!(
            parse_sha256_from_sums(&format!("{}\n", valid_hash.to_uppercase()), None).as_deref(),
            Some(valid_hash)
        );

        assert!(verify_sha256_hex(&valid_hash.to_uppercase(), valid_hash).is_ok());
        assert!(verify_sha256_hex(other_hash, valid_hash).is_err());
        assert!(verify_sha256_hex("not-a-hash", valid_hash).is_err());

        // Vérification réelle sur un fichier vide (SHA-256 connu d'un flux vide)
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let empty_file = std::env::temp_dir().join(format!(
            "tagcrate_sha256_empty_{}_{}.tmp",
            std::process::id(),
            nanos
        ));
        fs::write(&empty_file, b"").expect("create empty file");
        let computed = compute_file_sha256_hex(&empty_file).expect("compute sha256");
        let _ = fs::remove_file(&empty_file);
        assert!(verify_sha256_hex(&computed, valid_hash).is_ok());
    }

    #[test]
    fn parses_ffmpeg_and_ytdlp_versions_cleanly() {
        assert_eq!(
            parse_ffmpeg_version(
                "ffmpeg version 7.1-essentials_build-www.gyan.dev Copyright (c) 2000-2024 the FFmpeg developers\nbuilt with gcc"
            )
            .as_deref(),
            Some("7.1")
        );
        assert_eq!(
            parse_ffmpeg_version(
                "ffmpeg version 7.1.1 Copyright (c) 2000-2024 the FFmpeg developers"
            )
            .as_deref(),
            Some("7.1.1")
        );
        assert_eq!(
            parse_ffmpeg_version("ffmpeg version n7.1-12-gabc123 Copyright").as_deref(),
            Some("7.1-12-gabc123")
        );
        assert_eq!(parse_ffmpeg_version("   \n  "), None);

        assert_eq!(
            parse_ytdlp_version("2025.03.31\r\n").as_deref(),
            Some("2025.03.31")
        );
        assert_eq!(
            parse_ffmpeg_version("ffmpeg version 9.1-https://www.martin-riedl.de Copyright (c) 2000-2026"),
            Some("9.1".to_string())
        );
        assert_eq!(
            parse_ffmpeg_version("ffmpeg version 9.0.2-essentials_build-www.gyan.dev"),
            Some("9.0.2".to_string())
        );
        assert_eq!(parse_ytdlp_version("\n  2025.05.22  \n"), Some("2025.05.22".to_string()));
        assert_eq!(parse_ytdlp_version(""), None);
    }

    #[test]
    fn extracts_only_target_binaries_from_zip() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp_dir = std::env::temp_dir().join(format!(
            "tagcrate_zip_extract_{}_{}",
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&temp_dir).expect("create temp dir");

        let zip_path = temp_dir.join("bundle.zip");
        {
            let file = File::create(&zip_path).expect("create zip");
            let mut zip_writer = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();

            zip_writer
                .start_file("ffmpeg-7.1/bin/ffmpeg.exe", options)
                .expect("start ffmpeg");
            zip_writer.write_all(b"FFMPEG_BIN").expect("write ffmpeg");

            zip_writer
                .start_file("ffmpeg-7.1/bin/ffprobe.exe", options)
                .expect("start ffprobe");
            zip_writer.write_all(b"FFPROBE_BIN").expect("write ffprobe");

            zip_writer
                .start_file("ffmpeg-7.1/README.txt", options)
                .expect("start readme");
            zip_writer.write_all(b"IGNORED").expect("write readme");

            zip_writer.finish().expect("finish zip");
        }

        let bin_dir = temp_dir.join("bin");
        fs::create_dir_all(&bin_dir).expect("create bin dir");

        let extracted =
            extract_binaries_from_zip(&zip_path, &bin_dir, &["ffmpeg.exe", "ffprobe.exe"])
                .expect("extract target binaries");

        assert_eq!(extracted.len(), 2);
        assert_eq!(fs::read(bin_dir.join("ffmpeg.exe")).unwrap(), b"FFMPEG_BIN");
        assert_eq!(
            fs::read(bin_dir.join("ffprobe.exe")).unwrap(),
            b"FFPROBE_BIN"
        );
        assert!(!bin_dir.join("README.txt").exists());

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn resolves_macos_martin_riedl_redirect_and_parses_real_checksums() {
        let (zip_url, sha_url) = resolve_versioned_archive_and_sha256_urls(
            "https://ffmpeg.martin-riedl.de",
            "/download/macos/arm64/1795207104_9.1/ffmpeg.zip",
        )
        .expect("resolve relative Location header");
        assert_eq!(
            zip_url,
            "https://ffmpeg.martin-riedl.de/download/macos/arm64/1795207104_9.1/ffmpeg.zip"
        );
        assert_eq!(
            sha_url,
            "https://ffmpeg.martin-riedl.de/download/macos/arm64/1795207104_9.1/ffmpeg.zip.sha256"
        );
        assert!(resolve_versioned_archive_and_sha256_urls("https://ffmpeg.martin-riedl.de", "  ").is_err());

        // Format réel Martin Riedl macOS arm64 & amd64 (.sha256)
        let riedl_ffmpeg =
            "1f66e9a690a7f1c9e60b012379f8869c11818d1797f45b21dbb2f2564ba61ae1  ffmpeg.zip\n";
        let riedl_ffprobe =
            "6ef2df5f575042923a28537ab37adf936f28bf3e7b85de23a1447ed447ec1dbd  ffprobe.zip\n";
        assert_eq!(
            parse_sha256_from_sums(riedl_ffmpeg, Some("ffmpeg.zip")).as_deref(),
            Some("1f66e9a690a7f1c9e60b012379f8869c11818d1797f45b21dbb2f2564ba61ae1")
        );
        assert_eq!(
            parse_sha256_from_sums(riedl_ffprobe, Some("ffprobe.zip")).as_deref(),
            Some("6ef2df5f575042923a28537ab37adf936f28bf3e7b85de23a1447ed447ec1dbd")
        );

        // Format réel yt-dlp SHA2-256SUMS + sorties réelles Windows
        let ytdlp_sums = concat!(
            "622ed48023cac1daa52a3bf3a6ac38f03514de214b5f0fa069389fd0f6d17e5c  yt-dlp.exe\n",
            "57654854886d0398a798895aadf5173e2749fbb5e249b9f3728022ab376e11fb  yt-dlp_macos\n",
            "43fc87fc581f64b48c366ce20b9cacb9c2949cc1ac4b9eca56fe25ac52dbb63b  yt-dlp_macos.zip\n",
        );
        assert_eq!(
            parse_sha256_from_sums(ytdlp_sums, Some("yt-dlp_macos")).as_deref(),
            Some("57654854886d0398a798895aadf5173e2749fbb5e249b9f3728022ab376e11fb")
        );
        assert_eq!(
            parse_ffmpeg_version(
                "ffmpeg version 9.1-essentials_build-www.gyan.dev Copyright (c) 2000-2026 the FFmpeg developers"
            )
            .as_deref(),
            Some("9.1")
        );
        assert_eq!(parse_ytdlp_version("2026.11.23\r\n").as_deref(), Some("2026.11.23"));
    }

    #[test]
    fn parses_remote_versions_and_compares_semver_and_calver() {
        assert_eq!(
            parse_ytdlp_tag_from_redirect(
                "https://github.com/yt-dlp/yt-dlp/releases/tag/2026.11.23"
            )
            .as_deref(),
            Some("2026.11.23")
        );
        assert_eq!(
            parse_martin_riedl_version_from_location(
                "/download/macos/arm64/1795207104_9.1/ffmpeg.zip"
            )
            .as_deref(),
            Some("9.1")
        );

        assert!(is_remote_version_newer(Some("7.1"), Some("9.1")));
        assert!(is_remote_version_newer(Some("9.1"), Some("9.1.1")));
        assert!(is_remote_version_newer(
            Some("2026.10.15"),
            Some("2026.11.23")
        ));
        assert!(!is_remote_version_newer(Some("9.1"), Some("9.1")));
        assert!(!is_remote_version_newer(Some("9.2"), Some("9.1")));
        assert!(!is_remote_version_newer(
            Some("2026.11.23"),
            Some("2026.11.23")
        ));
        assert!(!is_remote_version_newer(None, Some("9.1")));
        assert!(!is_remote_version_newer(Some("9.1"), None));
    }

    #[test]
    fn removes_only_managed_binaries_in_app_bin_dir() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp_dir = std::env::temp_dir().join(format!(
            "tagcrate_remove_managed_{}_{}",
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&temp_dir).expect("create temp bin dir");

        let ff = managed_binary_path_in_dir(&temp_dir, "ffmpeg");
        let fp = managed_binary_path_in_dir(&temp_dir, "ffprobe");
        let yt = managed_binary_path_in_dir(&temp_dir, "yt-dlp");
        fs::write(&ff, b"ff").expect("write ffmpeg");
        fs::write(&fp, b"fp").expect("write ffprobe");
        fs::write(&yt, b"yt").expect("write yt-dlp");

        let removed_ff =
            remove_managed_dependency_in_dir(&temp_dir, "ffmpeg").expect("remove ffmpeg");
        assert_eq!(removed_ff, 2);
        assert!(!ff.exists());
        assert!(!fp.exists());
        assert!(yt.exists());

        let removed_yt =
            remove_managed_dependency_in_dir(&temp_dir, "yt-dlp").expect("remove yt-dlp");
        assert_eq!(removed_yt, 1);
        assert!(!yt.exists());

        assert!(remove_managed_dependency_in_dir(&temp_dir, "unknown").is_err());

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn marks_ytdlp_up_to_date_immediately_when_managed_matches_latest_release() {
        let managed_latest = BinaryDependencyStatus {
            name: "yt-dlp".to_string(),
            available: true,
            source: DependencySource::Managed,
            version: Some("2026.12.12".to_string()),
            binary_path: Some("C:/AppData/TagCrate/bin/yt-dlp.exe".to_string()),
        };

        let info = compute_dependency_update_info(
            "yt-dlp",
            &managed_latest,
            Some("2026.12.12".to_string()),
        );
        assert!(!info.update_available);
        assert_eq!(info.installed_version.as_deref(), Some("2026.12.12"));
        assert_eq!(info.latest_version.as_deref(), Some("2026.12.12"));

        // Ancienne version système -> mise à jour disponible
        let outdated_system = BinaryDependencyStatus {
            name: "yt-dlp".to_string(),
            available: true,
            source: DependencySource::System,
            version: Some("2025.09.26".to_string()),
            binary_path: Some("C:/WinGet/yt-dlp.exe".to_string()),
        };
        let outdated = compute_dependency_update_info(
            "yt-dlp",
            &outdated_system,
            Some("2026.12.12".to_string()),
        );
        assert!(outdated.update_available);
    }
}
