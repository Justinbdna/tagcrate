//! Moteur FFmpeg : détection, transcodage MP3 CBR 320 kbps et redimensionnement
//! de pochettes en JPEG baseline (SPECIFICATIONS.md §4.4 & §5.3 · Issues #15 & #16).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static FFMPEG_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Génère un nom de fichier temporaire strictement unique (PID + compteur atomique + horodatage)
/// afin d'éviter toute collision entre workers FFmpeg parallèles sous Windows.
pub fn unique_ffmpeg_temp_path(dir: &Path, prefix: &str, ext: &str) -> PathBuf {
    let seq = FFMPEG_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    let clean_ext = ext.trim().trim_start_matches('.');
    dir.join(format!(".{prefix}_{pid}_{seq}_{nanos}.{clean_ext}"))
}

/// Garde RAII garantissant la suppression d'un fichier temporaire sur toute sortie (retour, erreur ou panic).
pub struct TempFileGuard {
    path: Option<PathBuf>,
}

impl TempFileGuard {
    pub fn new(path: PathBuf) -> Self {
        Self { path: Some(path) }
    }

    pub fn path(&self) -> &Path {
        self.path.as_deref().expect("TempFileGuard already disarmed")
    }

    pub fn disarm(&mut self) -> Option<PathBuf> {
        self.path.take()
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if let Some(p) = self.path.take() {
            let _ = fs::remove_file(p);
        }
    }
}

/// Cible d'encodage audio effective après application du profil matériel et du format choisi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranscodeTarget {
    /// Copie directe sans ré-encodage (conserve le conteneur et le codec source).
    CopyOriginal,
    /// Transcodage MP3 CBR (`libmp3lame`, 44,1 kHz, stéréo) au débit demandé (`320`, `192` ou `128`).
    Mp3 { bitrate_kbps: u16 },
    /// Transcodage AAC-LC dans un conteneur M4A (`aac`, 44,1 kHz, stéréo, `-movflags +faststart`).
    AacM4a { bitrate_kbps: u16 },
}

impl TranscodeTarget {
    pub fn target_extension<'a>(&self, source_ext: &'a str) -> &'a str {
        match self {
            Self::CopyOriginal => source_ext,
            Self::Mp3 { .. } => "mp3",
            Self::AacM4a { .. } => "m4a",
        }
    }

    pub fn needs_transcode(&self) -> bool {
        !matches!(self, Self::CopyOriginal)
    }
}

use crate::api::apple_music::DownloadedArtwork;
use crate::deps;
use crate::models::{
    BinaryDependencyStatus, DependencySource, ExportFormatMode, FfmpegStatus, HardwareProfile,
};
use crate::process_util::std_command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FfmpegError {
    NotInstalled,
    ExecutionFailed(String),
}

impl std::fmt::Display for FfmpegError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FfmpegError::NotInstalled => write!(
                f,
                "FFmpeg introuvable dans le PATH : installez ffmpeg (ex. brew install ffmpeg) pour le transcodage MP3 320 kbps et le redimensionnement des pochettes."
            ),
            FfmpegError::ExecutionFailed(msg) => write!(f, "Erreur FFmpeg : {msg}"),
        }
    }
}

/// Détecte le binaire `ffmpeg` système (`PATH`, Homebrew, Winget/Chocolatey/Scoop).
fn resolve_system_ffmpeg_binary() -> Option<PathBuf> {
    let mut candidates: Vec<String> = vec!["ffmpeg".to_string()];

    #[cfg(unix)]
    {
        candidates.extend([
            "/opt/homebrew/bin/ffmpeg".to_string(),
            "/usr/local/bin/ffmpeg".to_string(),
            "/usr/bin/ffmpeg".to_string(),
        ]);
    }

    #[cfg(windows)]
    {
        candidates.push("ffmpeg.exe".to_string());
        if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
            let winget_link = PathBuf::from(&local_app_data)
                .join("Microsoft")
                .join("WinGet")
                .join("Links")
                .join("ffmpeg.exe");
            candidates.push(winget_link.to_string_lossy().into_owned());
        }
        if let Ok(program_data) = std::env::var("ProgramData") {
            let choco = PathBuf::from(&program_data)
                .join("chocolatey")
                .join("bin")
                .join("ffmpeg.exe");
            candidates.push(choco.to_string_lossy().into_owned());
        }
        if let Ok(user_profile) = std::env::var("USERPROFILE") {
            let scoop = PathBuf::from(&user_profile)
                .join("scoop")
                .join("shims")
                .join("ffmpeg.exe");
            candidates.push(scoop.to_string_lossy().into_owned());
        }
        candidates.push(r"C:\ffmpeg\bin\ffmpeg.exe".to_string());
    }

    let refs: Vec<&str> = candidates.iter().map(String::as_str).collect();
    resolve_ffmpeg_from_candidates(&refs)
}

/// Détecte `ffmpeg` avec priorité au binaire géré dans `app_data_dir()/bin/`,
/// puis repli automatique sur le binaire système.
pub fn resolve_ffmpeg_binary_with_source() -> Option<(PathBuf, DependencySource)> {
    deps::resolve_binary_with_priority(
        deps::get_managed_bin_dir().map(PathBuf::as_path),
        "ffmpeg",
        resolve_system_ffmpeg_binary,
    )
}

/// Détecte le binaire `ffmpeg` actif (`managed` prioritaire, sinon `system`).
pub fn resolve_ffmpeg_binary() -> Option<PathBuf> {
    resolve_ffmpeg_binary_with_source().map(|(path, _)| path)
}

fn resolve_ffmpeg_from_candidates(candidates: &[&str]) -> Option<PathBuf> {
    for candidate in candidates {
        let status = std_command(candidate)
            .arg("-version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if let Ok(exit) = status
            && exit.success()
        {
            return Some(PathBuf::from(candidate));
        }
    }
    None
}

/// Retourne l'état enrichi (`managed` / `system` / `missing`) de `ffmpeg`.
pub fn check_ffmpeg_dependency_status() -> BinaryDependencyStatus {
    let Some((bin, source)) = resolve_ffmpeg_binary_with_source() else {
        return BinaryDependencyStatus {
            name: "ffmpeg".to_string(),
            available: false,
            source: DependencySource::Missing,
            version: None,
            binary_path: None,
        };
    };

    let version = std_command(&bin)
        .arg("-version")
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .and_then(|stdout| deps::parse_ffmpeg_version(&stdout));

    BinaryDependencyStatus {
        name: "ffmpeg".to_string(),
        available: true,
        source,
        version,
        binary_path: Some(bin.to_string_lossy().into_owned()),
    }
}

/// Retourne l'état de disponibilité de `ffmpeg` pour l'interface Paramètres.
pub fn check_ffmpeg_status() -> FfmpegStatus {
    let dep = check_ffmpeg_dependency_status();
    FfmpegStatus {
        available: dep.available,
        version: dep.version,
        binary_path: dep.binary_path,
    }
}

/// Résout la cible d'encodage effective selon le profil matériel (`Standard`, `iPod`, `PSP`),
/// le format audio choisi (5 formats) et l'extension du fichier source.
pub fn resolve_transcode_target(
    profile: &HardwareProfile,
    format_mode: &ExportFormatMode,
    source_ext: &str,
) -> TranscodeTarget {
    let ext = source_ext.trim().trim_start_matches('.').to_ascii_lowercase();
    match profile {
        HardwareProfile::Psp => match format_mode {
            ExportFormatMode::Mp3192 => TranscodeTarget::Mp3 { bitrate_kbps: 192 },
            ExportFormatMode::Mp3128 => TranscodeTarget::Mp3 { bitrate_kbps: 128 },
            // PSP XMB exige MP3 CBR 44.1kHz (ID3v2.3) : Original et AAC basculent en MP3 320k.
            ExportFormatMode::Passthrough
            | ExportFormatMode::ForceMp3
            | ExportFormatMode::Aac256 => TranscodeTarget::Mp3 { bitrate_kbps: 320 },
        },
        HardwareProfile::Ipod => match format_mode {
            ExportFormatMode::Passthrough => {
                if matches!(ext.as_str(), "mp3" | "m4a" | "aac") {
                    TranscodeTarget::CopyOriginal
                } else {
                    TranscodeTarget::Mp3 { bitrate_kbps: 320 }
                }
            }
            ExportFormatMode::ForceMp3 => TranscodeTarget::Mp3 { bitrate_kbps: 320 },
            ExportFormatMode::Mp3192 => TranscodeTarget::Mp3 { bitrate_kbps: 192 },
            ExportFormatMode::Mp3128 => TranscodeTarget::Mp3 { bitrate_kbps: 128 },
            ExportFormatMode::Aac256 => TranscodeTarget::AacM4a { bitrate_kbps: 256 },
        },
        HardwareProfile::Standard => match format_mode {
            ExportFormatMode::Passthrough => TranscodeTarget::CopyOriginal,
            ExportFormatMode::ForceMp3 => TranscodeTarget::Mp3 { bitrate_kbps: 320 },
            ExportFormatMode::Mp3192 => TranscodeTarget::Mp3 { bitrate_kbps: 192 },
            ExportFormatMode::Mp3128 => TranscodeTarget::Mp3 { bitrate_kbps: 128 },
            ExportFormatMode::Aac256 => TranscodeTarget::AacM4a { bitrate_kbps: 256 },
        },
    }
}

/// Détermine si un fichier source doit être transcodé en MP3 selon le profil et le mode audio.
pub fn should_transcode_to_mp3(
    profile: &HardwareProfile,
    format_mode: &ExportFormatMode,
    source_ext: &str,
) -> bool {
    matches!(
        resolve_transcode_target(profile, format_mode, source_ext),
        TranscodeTarget::Mp3 { .. }
    )
}

/// Taille maximale (en pixels) de la pochette carrée pour un profil matériel.
pub fn max_artwork_size_for_profile(profile: &HardwareProfile) -> u32 {
    match profile {
        HardwareProfile::Standard => 1000,
        HardwareProfile::Ipod | HardwareProfile::Psp => 500,
    }
}

/// Indique si le profil exige une pochette strictement en JPEG baseline (pas de progressif ni WebP/PNG).
pub fn requires_baseline_jpeg(profile: &HardwareProfile) -> bool {
    matches!(profile, HardwareProfile::Ipod | HardwareProfile::Psp)
}

/// Vérifie au niveau des marqueurs binaires JPEG qu'une image est un JPEG baseline (`SOF0` `0xFF 0xC0`)
/// et non un JPEG progressif (`SOF2` `0xFF 0xC2`).
pub fn is_baseline_jpeg(bytes: &[u8]) -> bool {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return false;
    }

    let mut i = 2;
    let mut found_sof0 = false;

    while i + 1 < bytes.len() {
        if bytes[i] != 0xFF {
            i += 1;
            continue;
        }
        while i < bytes.len() && bytes[i] == 0xFF {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }

        let marker = bytes[i];
        i += 1;

        // Marqueurs sans longueur
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        if (0xD0..=0xD7).contains(&marker) || marker == 0x01 {
            continue;
        }

        if marker == 0xC0 {
            found_sof0 = true;
        } else if marker == 0xC2 {
            // Progressive DCT JPEG interdit sur iPod / PSP
            return false;
        }

        if i + 1 >= bytes.len() {
            break;
        }
        let seg_len = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
        if seg_len < 2 {
            break;
        }
        i = i.saturating_add(seg_len);
    }

    found_sof0
}

/// True Peak cible (dBTP) pour l'analyse et la normalisation EBU R128 (`loudnorm`).
pub const TRUE_PEAK_TARGET_DBTP: f64 = -1.0;

/// Loudness Range cible (LU) pour le filtre `loudnorm`.
pub const LOUDNESS_RANGE_TARGET_LU: f64 = 11.0;

/// Cible LUFS intégrée selon le profil matériel (`-14.0 LUFS` Standard, `-16.0 LUFS` iPod / PSP).
pub fn target_lufs_for_profile(profile: &HardwareProfile) -> f64 {
    match profile {
        HardwareProfile::Standard => -14.0,
        HardwareProfile::Ipod | HardwareProfile::Psp => -16.0,
    }
}

/// Mesure issue de la passe 1 FFmpeg `loudnorm` (`print_format=json`).
#[derive(Debug, Clone, PartialEq)]
pub struct LoudnormMeasurement {
    pub input_i: f64,
    pub input_tp: f64,
    pub input_lra: f64,
    pub input_thresh: f64,
    pub target_offset: f64,
    pub target_lufs: f64,
}

/// Tags ReplayGain standard prêts à être écrits dans le fichier audio exporté.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayGainValues {
    pub track_gain: String,
    pub track_peak: String,
}

fn parse_finite_json_f64(value: &serde_json::Value) -> Option<f64> {
    let parsed = value
        .as_f64()
        .or_else(|| value.as_str().and_then(|s| s.trim().parse::<f64>().ok()))?;
    parsed.is_finite().then_some(parsed)
}

/// Extrait et valide le bloc JSON final produit par `ffmpeg -af loudnorm=...:print_format=json`.
/// Retourne `None` proprement si la piste est silencieuse/inmesurable (`-inf`, `NaN`) ou si
/// la sortie ne contient pas de bloc JSON valide.
pub fn parse_loudnorm_json(stderr: &str, target_lufs: f64) -> Option<LoudnormMeasurement> {
    if !target_lufs.is_finite() {
        return None;
    }

    let end = stderr.rfind('}')?;
    let start = stderr[..end].rfind('{')?;
    let json_slice = &stderr[start..=end];
    let parsed: serde_json::Value = serde_json::from_str(json_slice).ok()?;

    let input_i = parse_finite_json_f64(parsed.get("input_i")?)?;
    let input_tp = parse_finite_json_f64(parsed.get("input_tp")?)?;
    let input_lra = parse_finite_json_f64(parsed.get("input_lra")?)?;
    let input_thresh = parse_finite_json_f64(parsed.get("input_thresh")?)?;
    let target_offset = parse_finite_json_f64(parsed.get("target_offset")?)?;

    Some(LoudnormMeasurement {
        input_i,
        input_tp,
        input_lra,
        input_thresh,
        target_offset,
        target_lufs,
    })
}

/// Calcule `REPLAYGAIN_TRACK_GAIN` (ex. `-2.35 dB`) et `REPLAYGAIN_TRACK_PEAK` (`0.XXXXXX`)
/// depuis une mesure `loudnorm` valide.
pub fn compute_replaygain_values(measurement: &LoudnormMeasurement) -> Option<ReplayGainValues> {
    if !measurement.input_i.is_finite()
        || !measurement.input_tp.is_finite()
        || !measurement.target_lufs.is_finite()
    {
        return None;
    }

    let raw_gain = (measurement.target_lufs - measurement.input_i).clamp(-48.0, 48.0);
    let gain_db = if raw_gain.abs() < 0.005 { 0.0 } else { raw_gain };
    let peak_linear = 10_f64.powf(measurement.input_tp / 20.0).clamp(0.0, 10.0);

    Some(ReplayGainValues {
        track_gain: format!("{gain_db:+.2} dB"),
        track_peak: format!("{peak_linear:.6}"),
    })
}

/// Valeurs ReplayGain post-normalisation (après passe 2 `loudnorm` linéaire vers `target_lufs` / `-1.0 dBTP`)
/// afin d'éviter une double atténuation sur les lecteurs compatibles ReplayGain.
pub fn normalized_replaygain_values() -> ReplayGainValues {
    let peak_linear = 10_f64.powf(TRUE_PEAK_TARGET_DBTP / 20.0).clamp(0.0, 1.0);
    ReplayGainValues {
        track_gain: "+0.00 dB".to_string(),
        track_peak: format!("{peak_linear:.6}"),
    }
}

/// Construit le filtre FFmpeg `loudnorm` passe 2 (mode linéaire) à partir d'une mesure passe 1.
pub fn build_loudnorm_pass2_filter(m: &LoudnormMeasurement) -> String {
    format!(
        "loudnorm=I={:.1}:TP={:.1}:LRA={:.1}:measured_I={:.2}:measured_TP={:.2}:measured_LRA={:.2}:measured_thresh={:.2}:offset={:.2}:linear=true:print_format=summary",
        m.target_lufs,
        TRUE_PEAK_TARGET_DBTP,
        LOUDNESS_RANGE_TARGET_LU,
        m.input_i,
        m.input_tp,
        m.input_lra,
        m.input_thresh,
        m.target_offset,
    )
}

/// Mesure la sonie EBU R128 (`loudnorm` passe 1) d'un fichier audio sans modifier la source.
/// Retourne `Ok(None)` pour une piste silencieuse/inmesurable (`-inf` / `NaN`).
pub fn measure_loudnorm(
    source_path: &Path,
    target_lufs: f64,
) -> Result<Option<LoudnormMeasurement>, FfmpegError> {
    let bin = resolve_ffmpeg_binary().ok_or(FfmpegError::NotInstalled)?;
    measure_loudnorm_with_binary(&bin, source_path, target_lufs)
}

pub fn measure_loudnorm_with_binary(
    ffmpeg_bin: &Path,
    source_path: &Path,
    target_lufs: f64,
) -> Result<Option<LoudnormMeasurement>, FfmpegError> {
    let filter = format!(
        "loudnorm=I={target_lufs:.1}:TP={TRUE_PEAK_TARGET_DBTP:.1}:LRA={LOUDNESS_RANGE_TARGET_LU:.1}:print_format=json"
    );

    let output = std_command(ffmpeg_bin)
        .args(["-hide_banner", "-nostats", "-i"])
        .arg(source_path)
        .args(["-vn", "-af", &filter, "-f", "null", "-"])
        .output()
        .map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                FfmpegError::NotInstalled
            } else {
                FfmpegError::ExecutionFailed(err.to_string())
            }
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(FfmpegError::ExecutionFailed(if stderr.is_empty() {
            format!("code de sortie {:?}", output.status.code())
        } else {
            stderr
        }));
    }

    let stderr = String::from_utf8_lossy(&output.stderr);
    Ok(parse_loudnorm_json(&stderr, target_lufs))
}

/// Transcode un fichier audio source vers la cible demandée (MP3 320/192/128k ou AAC 256k M4A)
/// avec passe 2 `loudnorm` optionnelle.
pub fn transcode_audio_with_loudnorm(
    source_path: &Path,
    dest_path: &Path,
    target: TranscodeTarget,
    loudnorm: Option<&LoudnormMeasurement>,
) -> Result<(), FfmpegError> {
    let bin = resolve_ffmpeg_binary().ok_or(FfmpegError::NotInstalled)?;
    transcode_audio_with_binary_and_loudnorm(&bin, source_path, dest_path, target, loudnorm)
}

pub fn transcode_audio_with_binary_and_loudnorm(
    ffmpeg_bin: &Path,
    source_path: &Path,
    dest_path: &Path,
    target: TranscodeTarget,
    loudnorm: Option<&LoudnormMeasurement>,
) -> Result<(), FfmpegError> {
    let mut cmd = std_command(ffmpeg_bin);
    cmd.args(["-y", "-v", "error", "-i"])
        .arg(source_path)
        .args(["-vn", "-map_metadata", "-1"]);

    if let Some(measurement) = loudnorm {
        let filter = build_loudnorm_pass2_filter(measurement);
        cmd.args(["-af", &filter]);
    }

    match target {
        TranscodeTarget::CopyOriginal => {
            return Err(FfmpegError::ExecutionFailed(
                "transcode_audio appelé sur CopyOriginal".to_string(),
            ));
        }
        TranscodeTarget::Mp3 { bitrate_kbps } => {
            let br = format!("{bitrate_kbps}k");
            cmd.args(["-c:a", "libmp3lame", "-b:a", &br, "-ar", "44100", "-ac", "2"]);
        }
        TranscodeTarget::AacM4a { bitrate_kbps } => {
            let br = format!("{bitrate_kbps}k");
            cmd.args([
                "-c:a",
                "aac",
                "-b:a",
                &br,
                "-ar",
                "44100",
                "-ac",
                "2",
                "-movflags",
                "+faststart",
            ]);
        }
    }

    let output = cmd
        .arg(dest_path)
        .output()
        .map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                FfmpegError::NotInstalled
            } else {
                FfmpegError::ExecutionFailed(err.to_string())
            }
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(FfmpegError::ExecutionFailed(if stderr.is_empty() {
            format!("code de sortie {:?}", output.status.code())
        } else {
            stderr
        }));
    }

    Ok(())
}

/// Transcode un fichier audio source vers un MP3 CBR 320 kbps (`libmp3lame`, `44.1 kHz`, stéréo).
pub fn transcode_to_mp3_320(source_path: &Path, dest_path: &Path) -> Result<(), FfmpegError> {
    transcode_to_mp3_320_with_loudnorm(source_path, dest_path, None)
}

/// Transcode un fichier audio source vers un MP3 CBR 320 kbps avec passe 2 `loudnorm` optionnelle.
pub fn transcode_to_mp3_320_with_loudnorm(
    source_path: &Path,
    dest_path: &Path,
    loudnorm: Option<&LoudnormMeasurement>,
) -> Result<(), FfmpegError> {
    transcode_audio_with_loudnorm(
        source_path,
        dest_path,
        TranscodeTarget::Mp3 { bitrate_kbps: 320 },
        loudnorm,
    )
}

pub fn transcode_to_mp3_320_with_binary(
    ffmpeg_bin: &Path,
    source_path: &Path,
    dest_path: &Path,
) -> Result<(), FfmpegError> {
    transcode_to_mp3_320_with_binary_and_loudnorm(ffmpeg_bin, source_path, dest_path, None)
}

pub fn transcode_to_mp3_320_with_binary_and_loudnorm(
    ffmpeg_bin: &Path,
    source_path: &Path,
    dest_path: &Path,
    loudnorm: Option<&LoudnormMeasurement>,
) -> Result<(), FfmpegError> {
    transcode_audio_with_binary_and_loudnorm(
        ffmpeg_bin,
        source_path,
        dest_path,
        TranscodeTarget::Mp3 { bitrate_kbps: 320 },
        loudnorm,
    )
}

/// Redimensionne une pochette en carré (`<= max_size_px`) et l'encode en **JPEG baseline** (`SOF0`).
pub fn resize_artwork_to_baseline_jpeg(
    artwork: &DownloadedArtwork,
    max_size_px: u32,
) -> Result<DownloadedArtwork, FfmpegError> {
    let bin = resolve_ffmpeg_binary().ok_or(FfmpegError::NotInstalled)?;
    resize_artwork_to_baseline_jpeg_with_binary(&bin, artwork, max_size_px)
}

pub fn resize_artwork_to_baseline_jpeg_with_binary(
    ffmpeg_bin: &Path,
    artwork: &DownloadedArtwork,
    max_size_px: u32,
) -> Result<DownloadedArtwork, FfmpegError> {
    if artwork.bytes.is_empty() {
        return Err(FfmpegError::ExecutionFailed(
            "Image pochette vide.".to_string(),
        ));
    }

    let in_ext = if artwork.mime_type.contains("png") {
        "png"
    } else if artwork.mime_type.contains("webp") {
        "webp"
    } else {
        "jpg"
    };

    let tmp_dir = std::env::temp_dir().join("tagcrate_ffmpeg_artwork");
    fs::create_dir_all(&tmp_dir)
        .map_err(|err| FfmpegError::ExecutionFailed(format!("dossier temp impossible : {err}")))?;

    let input_guard = TempFileGuard::new(unique_ffmpeg_temp_path(&tmp_dir, "art_in", in_ext));
    let output_guard = TempFileGuard::new(unique_ffmpeg_temp_path(&tmp_dir, "art_out", "jpg"));

    fs::write(input_guard.path(), &artwork.bytes)
        .map_err(|err| FfmpegError::ExecutionFailed(format!("écriture temp impossible : {err}")))?;

    let vf = format!(
        "crop=min(iw\\,ih):min(iw\\,ih),scale='min(iw,{max_size_px})':'min(ih,{max_size_px})'"
    );

    let output = std_command(ffmpeg_bin)
        .args(["-y", "-v", "error", "-i"])
        .arg(input_guard.path())
        .args([
            "-frames:v",
            "1",
            "-vf",
            &vf,
            "-c:v",
            "mjpeg",
            "-pix_fmt",
            "yuvj420p",
            "-q:v",
            "3",
        ])
        .arg(output_guard.path())
        .output()
        .map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                FfmpegError::NotInstalled
            } else {
                FfmpegError::ExecutionFailed(err.to_string())
            }
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(FfmpegError::ExecutionFailed(if stderr.is_empty() {
            format!("code de sortie {:?}", output.status.code())
        } else {
            stderr
        }));
    }

    let resized_bytes = fs::read(output_guard.path()).map_err(|err| {
        FfmpegError::ExecutionFailed(format!("lecture pochette redimensionnée impossible : {err}"))
    })?;

    if !is_baseline_jpeg(&resized_bytes) {
        return Err(FfmpegError::ExecutionFailed(
            "La pochette générée n'est pas un JPEG baseline valide.".to_string(),
        ));
    }

    Ok(DownloadedArtwork {
        bytes: resized_bytes,
        mime_type: "image/jpeg".to_string(),
    })
}

/// Prépare la pochette selon les règles du profil matériel (redimensionnement + JPEG baseline).
/// En cas d'absence de `ffmpeg`, retourne proprement la pochette d'origine si compatible, ou `None`.
pub fn prepare_artwork_for_profile(
    artwork: Option<&DownloadedArtwork>,
    profile: &HardwareProfile,
) -> Option<DownloadedArtwork> {
    let art = artwork?;
    if art.bytes.is_empty() {
        return None;
    }

    let max_px = max_artwork_size_for_profile(profile);
    let must_baseline = requires_baseline_jpeg(profile);
    let is_webp = art.mime_type.to_ascii_lowercase().contains("webp");

    if must_baseline || is_webp {
        match resize_artwork_to_baseline_jpeg(art, max_px) {
            Ok(processed) => return Some(processed),
            Err(_) if !must_baseline || is_baseline_jpeg(&art.bytes) => return Some(art.clone()),
            Err(_) => return None,
        }
    }

    // Profil Standard : redimensionne en JPEG baseline <= 1000px si FFmpeg est présent, sinon conserve tel quel
    match resize_artwork_to_baseline_jpeg(art, max_px) {
        Ok(processed) => Some(processed),
        Err(_) => Some(art.clone()),
    }
}

/// Extrait la durée en secondes depuis la dernière occurrence `time=HH:MM:SS.xx`
/// produite par `ffmpeg -v error -stats -i <file> -f null -`.
pub fn parse_ffmpeg_stats_duration_secs(stderr: &str) -> Option<u64> {
    let mut last_secs: Option<u64> = None;

    for token in stderr.split_whitespace() {
        let Some(raw_time) = token.strip_prefix("time=") else {
            continue;
        };
        if raw_time.starts_with('-') || raw_time.eq_ignore_ascii_case("N/A") {
            continue;
        }
        let mut parts = raw_time.split(':');
        let (Some(h_str), Some(m_str), Some(s_str)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        if parts.next().is_some() {
            continue;
        }
        let (Ok(hours), Ok(mins), Ok(secs)) = (
            h_str.parse::<u64>(),
            m_str.parse::<u64>(),
            s_str.parse::<f64>(),
        ) else {
            continue;
        };
        if !secs.is_finite() || secs < 0.0 {
            continue;
        }
        let total = hours
            .saturating_mul(3600)
            .saturating_add(mins.saturating_mul(60))
            .saturating_add(secs.floor() as u64);
        if total > 0 {
            last_secs = Some(total);
        }
    }

    last_secs
}

/// Fallback léger de mesure de durée pour les fichiers sans durée en en-tête
/// (ex. `.flac` encodés en flux avec `STREAMINFO.total_samples = 0`).
/// Utilise `process_util::std_command` (`CREATE_NO_WINDOW` sous Windows).
pub fn probe_audio_duration_secs(path: &Path) -> Option<u64> {
    let ffmpeg_bin = resolve_ffmpeg_binary()?;
    let output = std_command(&ffmpeg_bin)
        .args(["-v", "error", "-stats", "-i"])
        .arg(path)
        .args(["-f", "null", "-"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    parse_ffmpeg_stats_duration_secs(&stderr)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_transcode_and_artwork_rules_per_hardware_profile() {
        // Standard
        assert!(!should_transcode_to_mp3(
            &HardwareProfile::Standard,
            &ExportFormatMode::Passthrough,
            "flac"
        ));
        assert!(should_transcode_to_mp3(
            &HardwareProfile::Standard,
            &ExportFormatMode::ForceMp3,
            "flac"
        ));
        assert_eq!(max_artwork_size_for_profile(&HardwareProfile::Standard), 1000);
        assert!(!requires_baseline_jpeg(&HardwareProfile::Standard));

        // iPod : Passthrough MP3/M4A, transcode FLAC/WAV -> MP3 320k, pochette 600px baseline
        assert!(!should_transcode_to_mp3(
            &HardwareProfile::Ipod,
            &ExportFormatMode::Passthrough,
            "mp3"
        ));
        assert!(!should_transcode_to_mp3(
            &HardwareProfile::Ipod,
            &ExportFormatMode::Passthrough,
            "m4a"
        ));
        assert!(should_transcode_to_mp3(
            &HardwareProfile::Ipod,
            &ExportFormatMode::Passthrough,
            "flac"
        ));
        assert!(should_transcode_to_mp3(
            &HardwareProfile::Ipod,
            &ExportFormatMode::Passthrough,
            "wav"
        ));
        assert_eq!(max_artwork_size_for_profile(&HardwareProfile::Ipod), 500);
        assert!(requires_baseline_jpeg(&HardwareProfile::Ipod));

        // PSP : Force MP3 320k par défaut, pochette 500px baseline
        assert!(should_transcode_to_mp3(
            &HardwareProfile::Psp,
            &ExportFormatMode::Passthrough,
            "mp3"
        ));
        assert!(should_transcode_to_mp3(
            &HardwareProfile::Psp,
            &ExportFormatMode::Passthrough,
            "m4a"
        ));
        assert_eq!(max_artwork_size_for_profile(&HardwareProfile::Psp), 500);
        assert!(requires_baseline_jpeg(&HardwareProfile::Psp));
    }

    #[test]
    fn detects_baseline_jpeg_vs_progressive_jpeg_and_non_jpeg() {
        // Minimal baseline JPEG (SOI + SOF0 + EOI)
        let baseline = [
            0xFF, 0xD8, // SOI
            0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x00, 0x01, 0x00, 0x01, 0x01, 0x01, 0x11, 0x00, // SOF0
            0xFF, 0xD9, // EOI
        ];
        assert!(is_baseline_jpeg(&baseline));

        // Minimal progressive JPEG (SOI + SOF2 + EOI)
        let progressive = [
            0xFF, 0xD8, // SOI
            0xFF, 0xC2, 0x00, 0x0B, 0x08, 0x00, 0x01, 0x00, 0x01, 0x01, 0x01, 0x11, 0x00, // SOF2
            0xFF, 0xD9, // EOI
        ];
        assert!(!is_baseline_jpeg(&progressive));

        // PNG header is not JPEG
        assert!(!is_baseline_jpeg(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A]));
    }

    #[test]
    fn handles_missing_ffmpeg_binary_gracefully_without_crashing() {
        let missing = Path::new("/nonexistent/tagcrate_missing_ffmpeg_bin");
        let err = transcode_to_mp3_320_with_binary(
            missing,
            Path::new("/tmp/in.wav"),
            Path::new("/tmp/out.mp3"),
        )
        .expect_err("missing ffmpeg must return FfmpegError::NotInstalled");
        assert_eq!(err, FfmpegError::NotInstalled);
        assert!(err.to_string().contains("FFmpeg introuvable"));

        assert!(resolve_ffmpeg_from_candidates(&["/nonexistent/tagcrate_missing_ffmpeg"]).is_none());
    }

    #[test]
    fn resizes_image_to_baseline_jpeg_when_ffmpeg_is_installed() {
        let Some(ffmpeg_bin) = resolve_ffmpeg_binary() else {
            return;
        };

        // Génère un PNG synthétique 800x600 avec ffmpeg puis vérifie le redimensionnement 400px baseline JPEG
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let src_png = std::env::temp_dir().join(format!("tagcrate_art_src_{nanos}.png"));
        let gen_status = std_command(&ffmpeg_bin)
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=blue:s=800x600",
                "-frames:v",
                "1",
            ])
            .arg(&src_png)
            .status()
            .expect("generate synthetic png");
        assert!(gen_status.success());

        let png_bytes = fs::read(&src_png).expect("read synthetic png");
        let _ = fs::remove_file(&src_png);

        let art = DownloadedArtwork {
            bytes: png_bytes,
            mime_type: "image/png".to_string(),
        };

        let resized = resize_artwork_to_baseline_jpeg_with_binary(&ffmpeg_bin, &art, 400)
            .expect("resize to 400px baseline JPEG");
        assert_eq!(resized.mime_type, "image/jpeg");
        assert!(is_baseline_jpeg(&resized.bytes));
    }

    #[test]
    fn parses_real_loudnorm_json_and_handles_silent_or_invalid_output() {
        let real_stderr = r#"
[Parsed_loudnorm_0 @ 0x7f8b1c004a80]
{
	"input_i" : "-11.65",
	"input_tp" : "-0.10",
	"input_lra" : "6.40",
	"input_thresh" : "-22.12",
	"output_i" : "-14.02",
	"output_tp" : "-1.00",
	"output_lra" : "6.10",
	"output_thresh" : "-24.50",
	"normalization_type" : "dynamic",
	"target_offset" : "0.02"
}
"#;
        let parsed =
            parse_loudnorm_json(real_stderr, -14.0).expect("valid loudnorm JSON should parse");
        assert!((parsed.input_i - (-11.65)).abs() < 1e-6);
        assert!((parsed.input_tp - (-0.10)).abs() < 1e-6);
        assert!((parsed.input_lra - 6.40).abs() < 1e-6);
        assert!((parsed.input_thresh - (-22.12)).abs() < 1e-6);
        assert!((parsed.target_offset - 0.02).abs() < 1e-6);
        assert!((parsed.target_lufs - (-14.0)).abs() < 1e-6);

        // Piste silencieuse (-inf) -> None sans panic
        let silent_stderr = r#"
{
	"input_i" : "-inf",
	"input_tp" : "-inf",
	"input_lra" : "0.00",
	"input_thresh" : "-inf",
	"target_offset" : "inf"
}
"#;
        assert!(parse_loudnorm_json(silent_stderr, -14.0).is_none());

        // Valeurs NaN ou sortie invalide -> None
        let nan_stderr = r#"{"input_i":"NaN","input_tp":"0.0","input_lra":"1.0","input_thresh":"-20.0","target_offset":"0.0"}"#;
        assert!(parse_loudnorm_json(nan_stderr, -14.0).is_none());
        assert!(parse_loudnorm_json("no json here", -14.0).is_none());
    }

    #[test]
    fn computes_replaygain_values_and_builds_pass2_filter() {
        assert!((target_lufs_for_profile(&HardwareProfile::Standard) - (-14.0)).abs() < 1e-6);
        assert!((target_lufs_for_profile(&HardwareProfile::Ipod) - (-16.0)).abs() < 1e-6);
        assert!((target_lufs_for_profile(&HardwareProfile::Psp) - (-16.0)).abs() < 1e-6);

        let m = LoudnormMeasurement {
            input_i: -11.65,
            input_tp: -0.10,
            input_lra: 6.40,
            input_thresh: -22.12,
            target_offset: 0.02,
            target_lufs: -14.0,
        };

        let rg = compute_replaygain_values(&m).expect("ReplayGain calculation should succeed");
        assert_eq!(rg.track_gain, "-2.35 dB");
        assert_eq!(rg.track_peak, "0.988553");

        let post = normalized_replaygain_values();
        assert_eq!(post.track_gain, "+0.00 dB");
        assert_eq!(post.track_peak, "0.891251");

        let filter = build_loudnorm_pass2_filter(&m);
        assert!(filter.contains("loudnorm=I=-14.0:TP=-1.0:LRA=11.0"));
        assert!(filter.contains("measured_I=-11.65"));
        assert!(filter.contains("measured_TP=-0.10"));
        assert!(filter.contains("measured_LRA=6.40"));
        assert!(filter.contains("measured_thresh=-22.12"));
        assert!(filter.contains("offset=0.02"));
        assert!(filter.contains("linear=true"));
    }

    #[test]
    fn parses_ffmpeg_stats_duration_for_headerless_flac() {
        let stderr = "size=N/A time=00:00:12.40 bitrate=N/A speed=120x\rsize=N/A time=00:00:35.57 bitrate=N/A speed= 156x elapsed=0:00:00.22\n";
        assert_eq!(parse_ffmpeg_stats_duration_secs(stderr), Some(35));

        let long_track = "size=N/A time=01:02:05.89 bitrate=N/A";
        assert_eq!(parse_ffmpeg_stats_duration_secs(long_track), Some(3725));

        assert_eq!(
            parse_ffmpeg_stats_duration_secs("size=N/A time=N/A bitrate=N/A"),
            None
        );
        assert_eq!(
            parse_ffmpeg_stats_duration_secs("size=N/A time=-00:00:01.00"),
            None
        );
        assert_eq!(parse_ffmpeg_stats_duration_secs("time=00:00:00.00"), None);
    }

    #[test]
    fn resolves_all_five_export_formats_across_standard_ipod_and_psp() {
        // Standard : respecte exactement les 5 formats
        assert_eq!(
            resolve_transcode_target(&HardwareProfile::Standard, &ExportFormatMode::Passthrough, "flac"),
            TranscodeTarget::CopyOriginal
        );
        assert_eq!(
            resolve_transcode_target(&HardwareProfile::Standard, &ExportFormatMode::ForceMp3, "flac"),
            TranscodeTarget::Mp3 { bitrate_kbps: 320 }
        );
        assert_eq!(
            resolve_transcode_target(&HardwareProfile::Standard, &ExportFormatMode::Mp3192, "wav"),
            TranscodeTarget::Mp3 { bitrate_kbps: 192 }
        );
        assert_eq!(
            resolve_transcode_target(&HardwareProfile::Standard, &ExportFormatMode::Mp3128, "mp3"),
            TranscodeTarget::Mp3 { bitrate_kbps: 128 }
        );
        assert_eq!(
            resolve_transcode_target(&HardwareProfile::Standard, &ExportFormatMode::Aac256, "flac"),
            TranscodeTarget::AacM4a { bitrate_kbps: 256 }
        );

        // iPod : supporte MP3 (320/192/128), AAC 256k (M4A) et Original MP3/M4A (FLAC -> MP3 320k)
        assert_eq!(
            resolve_transcode_target(&HardwareProfile::Ipod, &ExportFormatMode::Passthrough, "m4a"),
            TranscodeTarget::CopyOriginal
        );
        assert_eq!(
            resolve_transcode_target(&HardwareProfile::Ipod, &ExportFormatMode::Passthrough, "flac"),
            TranscodeTarget::Mp3 { bitrate_kbps: 320 }
        );
        assert_eq!(
            resolve_transcode_target(&HardwareProfile::Ipod, &ExportFormatMode::Aac256, "flac"),
            TranscodeTarget::AacM4a { bitrate_kbps: 256 }
        );
        assert_eq!(
            resolve_transcode_target(&HardwareProfile::Ipod, &ExportFormatMode::Mp3192, "flac"),
            TranscodeTarget::Mp3 { bitrate_kbps: 192 }
        );

        // PSP : MP3 CBR uniquement (Original & AAC basculent en MP3 320k, 192k et 128k respectés)
        assert_eq!(
            resolve_transcode_target(&HardwareProfile::Psp, &ExportFormatMode::Passthrough, "flac"),
            TranscodeTarget::Mp3 { bitrate_kbps: 320 }
        );
        assert_eq!(
            resolve_transcode_target(&HardwareProfile::Psp, &ExportFormatMode::Aac256, "m4a"),
            TranscodeTarget::Mp3 { bitrate_kbps: 320 }
        );
        assert_eq!(
            resolve_transcode_target(&HardwareProfile::Psp, &ExportFormatMode::Mp3192, "mp3"),
            TranscodeTarget::Mp3 { bitrate_kbps: 192 }
        );
        assert_eq!(
            resolve_transcode_target(&HardwareProfile::Psp, &ExportFormatMode::Mp3128, "mp3"),
            TranscodeTarget::Mp3 { bitrate_kbps: 128 }
        );
    }
}
