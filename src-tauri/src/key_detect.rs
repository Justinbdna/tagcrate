//! Détection DSP de tonalité musicale (Key / Camelot Wheel) en Rust pur
//! via FFT (`rustfft`) + chromagramme 12 demi-tons + corrélation de Krumhansl-Schmuckler.
//!
//! Issue #41 : compatible Rekordbox, Serato, Traktor et VirtualDJ (`TKEY` / `INITIALKEY` / `initialkey`).

use std::f32::consts::PI;
use std::path::Path;

use rustfft::FftPlanner;
use rustfft::num_complex::Complex;

use crate::ffmpeg::resolve_ffmpeg_binary;
use crate::models::KeyFormat;
use crate::process_util::std_command;

pub const ANALYSIS_SAMPLE_RATE: u32 = 22_050;
const FFT_SIZE: usize = 4096;
const HOP_SIZE: usize = 2048;
const MIN_FREQ_HZ: f32 = 65.0;
const MAX_FREQ_HZ: f32 = 2000.0;
const MIN_RMS_ENERGY: f64 = 1e-5;
const MIN_CORRELATION: f64 = 0.20;

/// Profils de Krumhansl-Schmuckler (12 demi-tons à partir de la tonique).
const MAJOR_PROFILE: [f64; 12] = [
    6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
];
const MINOR_PROFILE: [f64; 12] = [
    6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
];

/// Représentation canonique d'une tonalité musicale (standard + roue Camelot).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MusicalKey {
    pub standard: &'static str,
    pub camelot: &'static str,
    pub pitch_class: usize,
    pub is_minor: bool,
}

/// Table bijective complète des 24 tonalités (12 majeures B + 12 mineures A).
/// Indexation : `0..12` = Majeures (C..B), `12..24` = Mineures (Cm..Bm).
pub const CAMELOT_TABLE: [MusicalKey; 24] = [
    // Majeures (C=0 .. B=11)
    MusicalKey { standard: "C", camelot: "8B", pitch_class: 0, is_minor: false },
    MusicalKey { standard: "Db", camelot: "3B", pitch_class: 1, is_minor: false },
    MusicalKey { standard: "D", camelot: "10B", pitch_class: 2, is_minor: false },
    MusicalKey { standard: "Eb", camelot: "5B", pitch_class: 3, is_minor: false },
    MusicalKey { standard: "E", camelot: "12B", pitch_class: 4, is_minor: false },
    MusicalKey { standard: "F", camelot: "7B", pitch_class: 5, is_minor: false },
    MusicalKey { standard: "F#", camelot: "2B", pitch_class: 6, is_minor: false },
    MusicalKey { standard: "G", camelot: "9B", pitch_class: 7, is_minor: false },
    MusicalKey { standard: "Ab", camelot: "4B", pitch_class: 8, is_minor: false },
    MusicalKey { standard: "A", camelot: "11B", pitch_class: 9, is_minor: false },
    MusicalKey { standard: "Bb", camelot: "6B", pitch_class: 10, is_minor: false },
    MusicalKey { standard: "B", camelot: "1B", pitch_class: 11, is_minor: false },
    // Mineures (Cm=0 .. Bm=11)
    MusicalKey { standard: "Cm", camelot: "5A", pitch_class: 0, is_minor: true },
    MusicalKey { standard: "C#m", camelot: "12A", pitch_class: 1, is_minor: true },
    MusicalKey { standard: "Dm", camelot: "7A", pitch_class: 2, is_minor: true },
    MusicalKey { standard: "Ebm", camelot: "2A", pitch_class: 3, is_minor: true },
    MusicalKey { standard: "Em", camelot: "9A", pitch_class: 4, is_minor: true },
    MusicalKey { standard: "Fm", camelot: "4A", pitch_class: 5, is_minor: true },
    MusicalKey { standard: "F#m", camelot: "11A", pitch_class: 6, is_minor: true },
    MusicalKey { standard: "Gm", camelot: "6A", pitch_class: 7, is_minor: true },
    MusicalKey { standard: "Abm", camelot: "1A", pitch_class: 8, is_minor: true },
    MusicalKey { standard: "Am", camelot: "8A", pitch_class: 9, is_minor: true },
    MusicalKey { standard: "Bbm", camelot: "3A", pitch_class: 10, is_minor: true },
    MusicalKey { standard: "Bm", camelot: "10A", pitch_class: 11, is_minor: true },
];

/// Retourne l'entrée canonique depuis `(pitch_class: 0..12, is_minor)`.
pub fn key_from_pitch_class(pitch_class: usize, is_minor: bool) -> Option<MusicalKey> {
    if pitch_class >= 12 {
        return None;
    }
    let idx = if is_minor { 12 + pitch_class } else { pitch_class };
    CAMELOT_TABLE.get(idx).copied()
}

/// Convertit une notation standard (ex. `"Am"`, `"F#m"`, `"C"`, `"Db"`) vers Camelot (`"8A"`, `"11A"`, `"8B"`, `"3B"`).
pub fn standard_to_camelot(raw: &str) -> Option<&'static str> {
    parse_musical_key(raw).map(|k| k.camelot)
}

/// Convertit une notation Camelot (ex. `"8A"`, `"08a"`, `"12B"`) vers la notation standard (`"Am"`, `"E"`).
pub fn camelot_to_standard(raw: &str) -> Option<&'static str> {
    let trimmed = raw.trim().to_ascii_uppercase();
    let trimmed = trimmed.strip_prefix('0').unwrap_or(&trimmed);
    CAMELOT_TABLE
        .iter()
        .find(|entry| entry.camelot == trimmed)
        .map(|entry| entry.standard)
}

/// Parse souplement une tonalité en notation Camelot (`8A`, `08a`, `12B`) ou standard
/// (`Am`, `A min`, `A minor`, `C`, `C maj`, `C#m`, `Db`, `G#m`, `Gb`, etc.).
pub fn parse_musical_key(raw: &str) -> Option<MusicalKey> {
    let cleaned = raw.trim().replace(['♯', '♭'], "");
    let raw_trimmed = raw.trim();
    if raw_trimmed.is_empty() {
        return None;
    }

    // 1. Notation Camelot directe (ex. "8A", "08A", "12b")
    let upper = raw_trimmed.to_ascii_uppercase();
    let camelot_candidate = upper.strip_prefix('0').unwrap_or(&upper);
    if let Some(entry) = CAMELOT_TABLE.iter().find(|e| e.camelot == camelot_candidate) {
        return Some(*entry);
    }

    // 2. Notation standard (gère ♯ / ♭, # / b, m / min / minor / maj / major)
    let normalized = raw_trimmed
        .replace('♯', "#")
        .replace('♭', "b")
        .replace([' ', '-', '_'], "");
    let _ = cleaned;
    let bytes = normalized.as_bytes();
    let first = (*bytes.first()?) as char;
    let base_pc: i32 = match first.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };

    let mut rest = &normalized[1..];
    let mut accidental: i32 = 0;
    if let Some(after) = rest.strip_prefix('#') {
        accidental = 1;
        rest = after;
    } else if let Some(after) = rest.strip_prefix('b').or_else(|| rest.strip_prefix('B')) {
        // Évite de confondre un suffixe seul; `b` après la note racine est un bémol
        accidental = -1;
        rest = after;
    }

    let suffix = rest.to_ascii_lowercase();
    let is_minor = match suffix.as_str() {
        "" | "maj" | "major" | "dur" => false,
        "m" | "min" | "minor" | "moll" => true,
        _ => return None,
    };

    let pc = (base_pc + accidental).rem_euclid(12) as usize;
    key_from_pitch_class(pc, is_minor)
}

/// Formate une tonalité selon la préférence utilisateur (`Camelot` -> `"8A"`, `Classic` -> `"Am"`).
/// Si la chaîne n'est pas reconnue, conserve la valeur nettoyée d'origine si non vide.
pub fn format_key_for_preference(raw: &str, format: KeyFormat) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(parsed) = parse_musical_key(trimmed) {
        return Some(match format {
            KeyFormat::Camelot => parsed.camelot.to_string(),
            KeyFormat::Classic => parsed.standard.to_string(),
        });
    }
    Some(trimmed.to_string())
}

fn pearson_correlation(x: &[f64; 12], y: &[f64; 12]) -> f64 {
    let mean_x = x.iter().sum::<f64>() / 12.0;
    let mean_y = y.iter().sum::<f64>() / 12.0;

    let mut num = 0.0;
    let mut den_x = 0.0;
    let mut den_y = 0.0;
    for i in 0..12 {
        let dx = x[i] - mean_x;
        let dy = y[i] - mean_y;
        num += dx * dy;
        den_x += dx * dx;
        den_y += dy * dy;
    }

    let denom = (den_x * den_y).sqrt();
    if denom <= 1e-12 || !denom.is_finite() {
        return 0.0;
    }
    num / denom
}

/// Détecte la tonalité musicale depuis un buffer PCM mono f32 (`sample_rate` typiquement `22050 Hz`).
/// Retourne `None` pour un signal silencieux, trop court ou sans corrélation harmonique fiable (`< 0.20`).
pub fn detect_key_from_samples(samples: &[f32], sample_rate: u32) -> Option<MusicalKey> {
    if samples.len() < FFT_SIZE || sample_rate == 0 {
        return None;
    }

    let energy_sum: f64 = samples
        .iter()
        .map(|&s| {
            let v = f64::from(s);
            v * v
        })
        .sum();
    let rms = (energy_sum / samples.len() as f64).sqrt();
    if !rms.is_finite() || rms < MIN_RMS_ENERGY {
        return None;
    }

    let hann: Vec<f32> = (0..FFT_SIZE)
        .map(|n| 0.5 * (1.0 - (2.0 * PI * n as f32 / (FFT_SIZE as f32 - 1.0)).cos()))
        .collect();

    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(FFT_SIZE);
    let mut buffer = vec![Complex { re: 0.0f32, im: 0.0f32 }; FFT_SIZE];

    let freq_per_bin = sample_rate as f32 / FFT_SIZE as f32;
    let min_bin = ((MIN_FREQ_HZ / freq_per_bin).ceil() as usize).max(1);
    let max_bin = ((MAX_FREQ_HZ / freq_per_bin).floor() as usize).min(FFT_SIZE / 2);
    if min_bin >= max_bin {
        return None;
    }

    // Pré-calcule le demi-ton cible (0..12, C=0..B=11, A4=440 Hz) pour chaque bin utile
    let bin_pitch_classes: Vec<(usize, usize)> = (min_bin..=max_bin)
        .map(|bin| {
            let freq = bin as f32 * freq_per_bin;
            let midi = 69.0 + 12.0 * (freq / 440.0).log2();
            let pc = (midi.round() as i32).rem_euclid(12) as usize;
            (bin, pc)
        })
        .collect();

    let mut chroma = [0.0f64; 12];
    let mut offset = 0usize;
    while offset + FFT_SIZE <= samples.len() {
        for i in 0..FFT_SIZE {
            buffer[i] = Complex {
                re: samples[offset + i] * hann[i],
                im: 0.0,
            };
        }

        fft.process(&mut buffer);

        for &(bin, pc) in &bin_pitch_classes {
            let c = buffer[bin];
            let power = f64::from(c.re) * f64::from(c.re) + f64::from(c.im) * f64::from(c.im);
            if power.is_finite() {
                chroma[pc] += power;
            }
        }

        offset += HOP_SIZE;
    }

    let chroma_sum: f64 = chroma.iter().sum();
    if !chroma_sum.is_finite() || chroma_sum <= 1e-12 {
        return None;
    }
    for value in &mut chroma {
        *value /= chroma_sum;
    }

    let mut best_corr = f64::NEG_INFINITY;
    let mut best_root = 0usize;
    let mut best_is_minor = false;

    for root in 0..12 {
        let mut rotated_chroma = [0.0f64; 12];
        for i in 0..12 {
            rotated_chroma[i] = chroma[(root + i) % 12];
        }

        let corr_major = pearson_correlation(&rotated_chroma, &MAJOR_PROFILE);
        if corr_major > best_corr {
            best_corr = corr_major;
            best_root = root;
            best_is_minor = false;
        }

        let corr_minor = pearson_correlation(&rotated_chroma, &MINOR_PROFILE);
        if corr_minor > best_corr {
            best_corr = corr_minor;
            best_root = root;
            best_is_minor = true;
        }
    }

    if !best_corr.is_finite() || best_corr < MIN_CORRELATION {
        return None;
    }

    key_from_pitch_class(best_root, best_is_minor)
}

/// Décode un extrait central de 45 s (PCM f32 mono 22050 Hz via FFmpeg + `process_util`)
/// en sautant les 15 % initiaux si la piste dépasse 60 s, puis détecte la tonalité musicale.
pub fn detect_key_from_file(
    path: &Path,
    duration_secs: Option<u64>,
) -> Result<Option<MusicalKey>, String> {
    if !path.is_file() {
        return Err(format!("Fichier audio introuvable : {}", path.display()));
    }

    let ffmpeg_bin = resolve_ffmpeg_binary().ok_or_else(|| {
        "FFmpeg introuvable : installez FFmpeg depuis Paramètres → Composants essentiels pour détecter la tonalité."
            .to_string()
    })?;

    let start_secs = duration_secs
        .filter(|&d| d > 60)
        .map(|d| ((d as f64) * 0.15).round() as u64)
        .unwrap_or(0);

    let mut cmd = std_command(&ffmpeg_bin);
    cmd.args(["-hide_banner", "-v", "error"]);
    if start_secs > 0 {
        cmd.args(["-ss", &start_secs.to_string()]);
    }
    let output = cmd
        .arg("-i")
        .arg(path)
        .args([
            "-vn",
            "-t",
            "45",
            "-ac",
            "1",
            "-ar",
            "22050",
            "-f",
            "f32le",
            "pipe:1",
        ])
        .output()
        .map_err(|err| format!("Impossible d'exécuter FFmpeg pour l'analyse de tonalité : {err}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("Échec FFmpeg lors de l'analyse de tonalité (code {:?}).", output.status.code())
        } else {
            format!("Échec FFmpeg lors de l'analyse de tonalité : {stderr}")
        });
    }

    let samples: Vec<f32> = output
        .stdout
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&chunk| f32::from_le_bytes(chunk))
        .collect();

    Ok(detect_key_from_samples(&samples, ANALYSIS_SAMPLE_RATE))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn synthesize_chord(freqs_hz: &[f32], duration_secs: f32, sample_rate: u32) -> Vec<f32> {
        let total = (duration_secs * sample_rate as f32) as usize;
        let amp = 0.5 / (freqs_hz.len().max(1) as f32);
        (0..total)
            .map(|n| {
                let t = n as f32 / sample_rate as f32;
                freqs_hz
                    .iter()
                    .map(|&f| (2.0 * PI * f * t).sin() * amp)
                    .sum()
            })
            .collect()
    }

    #[test]
    fn detects_synthetic_c_major_a_minor_and_silence() {
        // Accord de Do majeur (C4 = 261.63 Hz, E4 = 329.63 Hz, G4 = 392.00 Hz)
        let c_major_samples =
            synthesize_chord(&[261.63, 329.63, 392.00, 523.25], 2.0, ANALYSIS_SAMPLE_RATE);
        let c_key = detect_key_from_samples(&c_major_samples, ANALYSIS_SAMPLE_RATE)
            .expect("C major chord should be detected");
        assert_eq!(c_key.standard, "C");
        assert_eq!(c_key.camelot, "8B");

        // Accord de La mineur (A3 = 220.00 Hz, C4 = 261.63 Hz, E4 = 329.63 Hz, A4 = 440.00 Hz)
        let a_minor_samples =
            synthesize_chord(&[220.00, 261.63, 329.63, 440.00], 2.0, ANALYSIS_SAMPLE_RATE);
        let a_key = detect_key_from_samples(&a_minor_samples, ANALYSIS_SAMPLE_RATE)
            .expect("A minor chord should be detected");
        assert_eq!(a_key.standard, "Am");
        assert_eq!(a_key.camelot, "8A");

        // Silence -> None
        let silence = vec![0.0f32; ANALYSIS_SAMPLE_RATE as usize * 2];
        assert_eq!(detect_key_from_samples(&silence, ANALYSIS_SAMPLE_RATE), None);
    }

    #[test]
    fn camelot_table_has_all_24_bijective_entries() {
        assert_eq!(CAMELOT_TABLE.len(), 24);
        let mut seen_camelot = HashSet::new();
        let mut seen_standard = HashSet::new();

        for entry in CAMELOT_TABLE {
            assert!(seen_camelot.insert(entry.camelot));
            assert!(seen_standard.insert(entry.standard));
            assert_eq!(standard_to_camelot(entry.standard), Some(entry.camelot));
            assert_eq!(camelot_to_standard(entry.camelot), Some(entry.standard));
            assert_eq!(parse_musical_key(entry.camelot), Some(entry));
            assert_eq!(parse_musical_key(entry.standard), Some(entry));
        }

        for n in 1..=12 {
            let a = format!("{n}A");
            let b = format!("{n}B");
            assert!(seen_camelot.contains(a.as_str()), "missing {a}");
            assert!(seen_camelot.contains(b.as_str()), "missing {b}");
        }

        // Alias enharmoniques courants
        assert_eq!(standard_to_camelot("G#m"), Some("1A"));
        assert_eq!(standard_to_camelot("C#"), Some("3B"));
        assert_eq!(standard_to_camelot("Gb"), Some("2B"));
        assert_eq!(camelot_to_standard("08a"), Some("Am"));
    }
}
