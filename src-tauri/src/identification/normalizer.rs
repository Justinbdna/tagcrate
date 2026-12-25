//! Module 1 : Normalisation Unicode NFC, nettoyage déterministe des chaînes de recherche
//! et construction de requêtes API propres (`Artiste principal + Titre`) — Issue #84.
//!
//! Ce module est 100 % pur et testable indépendamment : aucune I/O disque ni appel réseau.

use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

use crate::models::ExistingTrackTags;
use crate::tagger::rules::{
    detect_protected_keyword, extract_folder_hints, extract_primary_artist,
    looks_like_dirty_tag, normalize_apostrophes, normalize_genre_to_english,
    split_artist_title, strip_duplicate_copy_suffix, strip_feat_from_title,
};

/// Marqueur de numéro de partie extrait d'un titre (ex. `Part I` = 1, `Pt. 2` = 2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartMarker {
    pub number: u8,
    pub raw_label: String,
}

/// Contexte de cohésion d'album/dossier local (garde-fou anti-éclatement des albums live).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LocalAlbumContext {
    pub album_name: Option<String>,
    pub folder_name: Option<String>,
    pub track_count_in_group: usize,
    pub median_duration_secs: Option<u64>,
    pub is_live_album: bool,
    pub live_track_count_in_group: usize,
}

/// Requête d'identification normalisée, séparant strictement :
/// - `primary_artist` (artiste principal unique pour l'API)
/// - `featured_artists` (extraits et conservés séparément, jamais empilés dans `api_query`)
/// - `clean_title` (titre sans featurings ni mentions parasites, NFC)
/// - `full_title_hint` (titre complet avec featurings / numéro de partie, NFC)
/// - `album_hint` (indice album conservé pour le scoring/cohésion, jamais collé brut dans `api_query`)
/// - `api_query` (chaîne légère envoyée aux APIs : `Artiste principal + Titre`, NFC)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedQuery {
    pub primary_artist: Option<String>,
    pub featured_artists: Vec<String>,
    pub clean_title: String,
    pub full_title_hint: String,
    pub album_hint: Option<String>,
    pub api_query: String,
    pub protected_keyword: Option<&'static str>,
    pub duration_secs: Option<u64>,
    pub local_part_number: Option<PartMarker>,
    pub local_album_cohesion: Option<LocalAlbumContext>,
}

const GENERIC_ARTIST_PLACEHOLDERS: &[&str] = &[
    "various artists",
    "various",
    "multi interpretes",
    "multi artistes",
    "compilation",
    "unknown",
    "unknown artist",
    "artiste inconnu",
    "inconnu",
];

const GARBAGE_GENRES: &[&str] = &[
    "",
    "genre inconnu",
    "unknown genre",
    "unknown",
    "inconnu",
    "none",
    "null",
    "undefined",
    "n a",
    "na",
    "other",
    "autre",
    "genre",
    "misc",
    "divers",
    "255",
];

const LIVE_ALBUM_MARKERS: &[&str] = &[
    "world tour",
    "stadium tour",
    "arena tour",
    "in concert",
    "concert",
    "live at",
    "live from",
    "live in",
    "live on",
    "mtv unplugged",
    "unplugged",
    "chromatica ball",
    "monster ball",
    "born this way ball",
    "eras tour",
    "live lounge",
    "tour live",
    "ball tour",
    "festival live",
    "live session",
    "live album",
    "en concert",
    "tournée",
    "tournee",
];

fn whitespace_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\s+").expect("valid whitespace regex"))
}

fn filename_leading_num_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)^\s*(?:(?:track|piste)\s+)?(?:[\(\[]\s*(?:\d{1,2}\s*[-.]\s*)?\d{1,3}\s*[\)\]]\s*(?:[-._–—]+\s*|\s+)|(?:\d{1,2}\s*[-.]\s*)?\d{1,3}(?:\s*[-._–—)\]]+\s*|\s+))",
        )
        .expect("valid filename leading number regex")
    })
}

fn tag_leading_num_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)^\s*(?:(?:track|piste)\s+)?(?:[\(\[]\s*(?:\d{1,2}\s*[-.]\s*)?\d{1,3}\s*[\)\]]\s*(?:[-._–—]+\s*|\s+)|(?:\d{1,2}\s*[-.]\s*)\d{1,3}(?:\s*[-._–—)\]]*\s*|\s+)|0\d{1,2}(?:\s*[-._–—)\]]+\s*|\s+)|\d{1,3}\s*[-._–—)\]]+\s*)",
        )
        .expect("valid tag leading number regex")
    })
}

fn parasitic_brackets_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)[\(\[](?:official\s*(?:music\s*)?(?:video|audio|lyric\s*video|visualizer)|clip(?:\s*officiel)?|audio\s*officiel|vid[ée]o\s*officielle|lyrics?(?:\s*video)?|paroles|audio|(?:full\s*)?hd|hq|4k|320\s*kbps|explicit|clean|music\s*video|visualizer|exclus?|unreleased|tiktok|prod\.?(?:\s+by)?\s+[^\)\]]+|@[^\)\]]+)[\)\]]",
        )
        .expect("valid parasitic brackets regex")
    })
}

fn bare_handle_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[\s,;/|])@[a-z0-9_.\-]+").expect("valid @handle regex")
    })
}

fn bare_prod_by_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:^|\s|[-–—|,/])prod\.?\s+by\s+[^\(\)\[\]|–—]+|(?:\s*[-–—|]\s*|\s+)prod\.?\s+@?[a-z0-9_.\-]+(?:\s+[a-z0-9_.\-]+){0,2}\s*$",
        )
        .expect("valid prod by regex")
    })
}

fn bare_clip_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:\s*[-–—|]\s*|\s+)(?:clip\s+officiel|official\s+music\s+video|official\s+video|official\s+audio)\b")
            .expect("valid bare clip regex")
    })
}

fn leading_unreleased_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^\s*[!¡]*\s*(?:unreleased|exclus?)\s*(?:[-–—:]\s*|\s+)")
            .expect("valid leading unreleased regex")
    })
}

fn part_marker_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\b(part|pt\.?|partie)\s*(viii|vii|iii|vi|iv|ii|ix|x|v|i|\d{1,2})\b")
            .expect("valid part marker regex")
    })
}

fn title_feat_paren_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\s*[\(\[]\s*(?:feat\.?|ft\.?|featuring|with)\s+([^\)\]]+)[\)\]]")
            .expect("valid title feat paren regex")
    })
}

fn title_feat_bare_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\s+(?:feat\.?|ft\.?|featuring)\s+([^\(\)\[\]]+)")
            .expect("valid title feat bare regex")
    })
}

fn artist_feat_paren_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^(.+?)\s*[\(\[]\s*(?:feat\.?|ft\.?|featuring|with)\s+([^\)\]]+)[\)\]]\s*$")
            .expect("valid artist feat paren regex")
    })
}

fn artist_feat_bare_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^(.+?)\s+(?:feat\.?|ft\.?|featuring|with)\s+(.+)$")
            .expect("valid artist feat bare regex")
    })
}

fn feat_split_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:\s*[,&;+]\s*|\s+(?:and|et|feat\.?|ft\.?|featuring|with)\s+)")
            .expect("valid feat split regex")
    })
}

/// Normalise une chaîne en **Unicode NFC** (forme canonique composée).
/// Corrige systématiquement les noms NFD issus de macOS / HFS+ / APFS (ex. `De\u{0301}ga\u{0302}ts` → `Dégâts`).
pub fn to_nfc(input: &str) -> String {
    input.nfc().collect()
}

/// Normalise en NFC puis compacte les espaces multiples et apostrophes typographiques.
pub fn normalize_text_nfc(input: &str) -> String {
    let nfc = to_nfc(input);
    let apo = normalize_apostrophes(&nfc).replace('，', ", ");
    whitespace_re().replace_all(apo.trim(), " ").into_owned()
}

/// Normalise une chaîne pour le matching flou : décomposition NFD sans marques combinantes,
/// pliage des ligatures (`œ`, `æ`, `ß`), minuscules et ponctuation convertie en espaces.
pub fn normalize_for_match_unicode(input: &str) -> String {
    let apo = normalize_apostrophes(input).to_lowercase();
    let mut folded = String::with_capacity(apo.len());
    for ch in apo.nfd() {
        if is_combining_mark(ch) {
            continue;
        }
        match ch {
            'œ' => folded.push_str("oe"),
            'æ' => folded.push_str("ae"),
            'ß' => folded.push_str("ss"),
            c if c.is_alphanumeric() => folded.push(c),
            _ => folded.push(' '),
        }
    }
    whitespace_re().replace_all(folded.trim(), " ").into_owned()
}

fn is_emoji_or_decorative(ch: char) -> bool {
    let code = ch as u32;
    matches!(
        code,
        0x200B..=0x200F
            | 0x2028..=0x202F
            | 0x2060
            | 0xFEFF
            | 0x2300..=0x23FF
            | 0x2600..=0x27BF
            | 0x2B00..=0x2BFF
            | 0xFE00..=0xFE0F
            | 0x1F000..=0x1FFFF
    )
}

/// Retire emojis, pictographes et caractères invisibles (zero-width / variation selectors).
pub fn strip_emojis_and_symbols(input: &str) -> String {
    input
        .chars()
        .filter(|&c| !c.is_control() && !is_emoji_or_decorative(c))
        .collect()
}

fn collapse_spaces(input: &str) -> String {
    whitespace_re().replace_all(input.trim(), " ").into_owned()
}

fn clean_label_internal(raw: &str, aggressive_numeric_prefix: bool) -> String {
    let nfc = to_nfc(raw);
    let apo = normalize_apostrophes(&nfc);
    let no_emoji = strip_emojis_and_symbols(&apo);
    let no_tildes = no_emoji.replace('~', " ");
    let no_brackets = parasitic_brackets_re().replace_all(&no_tildes, " ");
    let no_handles = bare_handle_re().replace_all(&no_brackets, " ");
    let no_prod = bare_prod_by_re().replace_all(&no_handles, " ");
    let no_bare_clip = bare_clip_re().replace_all(&no_prod, " ");
    let no_copy = strip_duplicate_copy_suffix(&no_bare_clip);
    let no_underscores = no_copy.replace('_', " ");

    let without_unreleased = if let Some(m) = leading_unreleased_re().find(&no_underscores)
        && !no_underscores[m.end()..].trim().is_empty()
    {
        &no_underscores[m.end()..]
    } else {
        no_underscores.as_str()
    };

    let prefix_re = if aggressive_numeric_prefix {
        filename_leading_num_re()
    } else {
        tag_leading_num_re()
    };
    let without_prefix = prefix_re.replace(without_unreleased, "");
    let cleaned = collapse_spaces(&without_prefix)
        .trim_matches(|c: char| matches!(c, '-' | '–' | '—' | '|' | ','))
        .trim()
        .to_string();

    if cleaned.is_empty() {
        to_nfc(&collapse_spaces(&no_underscores))
    } else {
        to_nfc(&cleaned)
    }
}

/// Nettoyage déterministe d'une chaîne brute de recherche ou d'un tag titre :
/// - Unicode NFC
/// - suppression des tildes (`~`), emojis (`✨`), mentions `(CLIP)`, `@handle`, `Prod. By`
/// - suppression des préfixes numériques (`008 -`, `14. `, `1-45.`), underscores et suffixes de copie.
pub fn clean_query_string(raw: &str) -> String {
    clean_label_internal(raw, true)
}

/// Nettoyage d'un tag titre existant (préserve les titres légitimes commençant par un nombre
/// sans séparateur comme `7 Rings` ou `21 Questions`, tout en retirant `008 -`, `14. `, `1-45.`, `05 `).
pub fn clean_title_tag(raw: &str) -> String {
    clean_label_internal(raw, false)
}

/// Nettoie un nom de fichier audio (sans son extension) en NFC.
pub fn clean_filename_stem_nfc(file_name: &str) -> String {
    let stem = file_name
        .rsplit_once('.')
        .map(|(base, _)| base)
        .unwrap_or(file_name);
    clean_query_string(stem)
}

/// Indique si une valeur d'artiste est un placeholder générique inutilisable.
pub fn is_generic_artist_placeholder(value: &str) -> bool {
    let norm = normalize_for_match_unicode(value);
    norm.is_empty() || GENERIC_ARTIST_PLACEHOLDERS.contains(&norm.as_str())
}

/// Indique si une chaîne de genre est une valeur poubelle (`Genre Inconnu`, `Unknown Genre`, `255`, etc.).
pub fn is_garbage_genre(raw: &str) -> bool {
    let norm = normalize_for_match_unicode(raw);
    if GARBAGE_GENRES.contains(&norm.as_str()) {
        return true;
    }
    // Rejette les codes numériques ID3v1 bruts (ex. "12", "(255)")
    norm.chars().all(|c| c.is_ascii_digit() || c.is_whitespace())
}

/// Nettoie et normalise un genre en NFC ; retourne `None` pour toute valeur vide ou poubelle
/// (garantit que `"Genre Inconnu"` n'est jamais écrit).
pub fn clean_genre(raw: Option<&str>) -> Option<String> {
    let trimmed = raw.map(normalize_text_nfc).filter(|s| !s.is_empty())?;
    if is_garbage_genre(&trimmed) {
        return None;
    }
    let normalized = normalize_genre_to_english(&trimmed);
    let nfc = normalize_text_nfc(&normalized);
    if nfc.is_empty() || is_garbage_genre(&nfc) {
        None
    } else {
        Some(nfc)
    }
}

/// Extrait le numéro de partie d'un titre (`Part I` -> 1, `Pt. 2` -> 2, `Part III` -> 3).
pub fn extract_part_number(title: &str) -> Option<PartMarker> {
    let nfc = to_nfc(title);
    let caps = part_marker_re().captures(&nfc)?;
    let full = caps.get(0)?.as_str().trim().to_string();
    let token = caps.get(2)?.as_str().to_ascii_lowercase();
    let number = match token.as_str() {
        "i" => 1,
        "ii" => 2,
        "iii" => 3,
        "iv" => 4,
        "v" => 5,
        "vi" => 6,
        "vii" => 7,
        "viii" => 8,
        "ix" => 9,
        "x" => 10,
        other => other.parse::<u8>().ok().filter(|&n| (1..=20).contains(&n))?,
    };
    Some(PartMarker {
        number,
        raw_label: full,
    })
}

/// Sépare un champ artiste et/ou titre en `(artiste_principal, liste_featurings_dédupliqués)`.
pub fn split_primary_and_featurings(
    raw_artist: Option<&str>,
    raw_title: &str,
) -> (Option<String>, Vec<String>, String) {
    let mut raw_feat_chunks: Vec<String> = Vec::new();
    let mut primary_artist: Option<String> = None;

    if let Some(artist_input) = raw_artist {
        let mut current = normalize_text_nfc(artist_input);
        loop {
            if let Some(caps) = artist_feat_paren_re().captures(&current.clone()) {
                let left = collapse_spaces(caps.get(1).map(|m| m.as_str()).unwrap_or(&current));
                let right = collapse_spaces(caps.get(2).map(|m| m.as_str()).unwrap_or(""));
                if !left.is_empty() {
                    current = left;
                }
                if !right.is_empty() {
                    raw_feat_chunks.push(right);
                }
            } else if let Some(caps) = artist_feat_bare_re().captures(&current.clone()) {
                let left = collapse_spaces(caps.get(1).map(|m| m.as_str()).unwrap_or(&current));
                let right = collapse_spaces(caps.get(2).map(|m| m.as_str()).unwrap_or(""));
                if !left.is_empty() {
                    current = left;
                }
                if !right.is_empty() {
                    raw_feat_chunks.push(right);
                }
            } else {
                break;
            }
        }

        // Gère les listes d'artistes du type "Bad Gyal, Tokischa & Young Miko"
        let main = extract_primary_artist(&current);
        if !main.is_empty() && !is_generic_artist_placeholder(&main) {
            primary_artist = Some(to_nfc(&main));
            if current.len() > main.len() {
                let remainder = current[main.len()..]
                    .trim_start_matches(|c: char| {
                        matches!(c, ',' | '&' | '/' | '+' | ' ' | 'x' | 'X')
                    })
                    .trim();
                if !remainder.is_empty() {
                    raw_feat_chunks.push(remainder.to_string());
                }
            }
        }
    }

    let nfc_title = normalize_text_nfc(raw_title);
    for caps in title_feat_paren_re().captures_iter(&nfc_title) {
        if let Some(m) = caps.get(1) {
            let chunk = collapse_spaces(m.as_str());
            if !chunk.is_empty() {
                raw_feat_chunks.push(chunk);
            }
        }
    }
    let without_paren = title_feat_paren_re().replace_all(&nfc_title, " ");
    for caps in title_feat_bare_re().captures_iter(&without_paren) {
        if let Some(m) = caps.get(1) {
            let chunk = collapse_spaces(m.as_str());
            if !chunk.is_empty() {
                raw_feat_chunks.push(chunk);
            }
        }
    }

    let clean_title = to_nfc(&strip_feat_from_title(&nfc_title));
    let primary_norm = primary_artist
        .as_deref()
        .map(normalize_for_match_unicode)
        .unwrap_or_default();

    let mut seen: Vec<String> = Vec::new();
    let mut featured_artists: Vec<String> = Vec::new();
    for chunk in raw_feat_chunks {
        for part in feat_split_re().split(&chunk) {
            let cleaned = normalize_text_nfc(part)
                .trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | '-' | ',' | ';'))
                .trim()
                .to_string();
            let norm = normalize_for_match_unicode(&cleaned);
            if norm.is_empty()
                || (!primary_norm.is_empty() && norm == primary_norm)
                || seen.contains(&norm)
            {
                continue;
            }
            seen.push(norm);
            featured_artists.push(cleaned);
        }
    }

    let effective_clean_title = if clean_title.is_empty() {
        nfc_title
    } else {
        clean_title
    };

    (primary_artist, featured_artists, effective_clean_title)
}

/// Détecte si un nom d'album ou de dossier correspond à un concert / album live.
pub fn looks_like_live_album_or_folder(name: &str) -> bool {
    let norm = normalize_for_match_unicode(name);
    if norm.is_empty() {
        return false;
    }
    if detect_protected_keyword(name) == Some("live") {
        return true;
    }
    LIVE_ALBUM_MARKERS.iter().any(|marker| norm.contains(marker))
}

/// Construit une table de contextes de cohésion d'album/dossier local pour un lot de pistes
/// (permet de détecter un concert complet de 13 pistes type *The Chromatica Ball* et
/// d'empêcher son éclatement vers des albums studio).
pub fn build_local_album_contexts<'a, I>(items: I) -> HashMap<String, LocalAlbumContext>
where
    I: IntoIterator<Item = (&'a str, &'a Path, &'a ExistingTrackTags)>,
{
    struct GroupBucket {
        album_name: Option<String>,
        folder_name: Option<String>,
        track_ids: Vec<String>,
        durations: Vec<u64>,
        live_tracks: usize,
    }

    let mut buckets: HashMap<String, GroupBucket> = HashMap::new();

    for (track_id, path, tags) in items {
        let album_clean = tags
            .album
            .as_deref()
            .map(normalize_text_nfc)
            .filter(|s| !s.is_empty() && !looks_like_dirty_tag(s));
        let folder_clean = path
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .map(normalize_text_nfc)
            .filter(|s| !s.is_empty());

        let key = if let Some(alb) = album_clean.as_deref() {
            format!("album::{}", normalize_for_match_unicode(alb))
        } else if let Some(dir) = folder_clean.as_deref() {
            format!("folder::{}", normalize_for_match_unicode(dir))
        } else {
            continue;
        };

        let is_track_live = tags
            .title
            .as_deref()
            .is_some_and(|t| detect_protected_keyword(t) == Some("live"))
            || path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|f| detect_protected_keyword(f) == Some("live"));

        let entry = buckets.entry(key).or_insert_with(|| GroupBucket {
            album_name: album_clean.clone(),
            folder_name: folder_clean.clone(),
            track_ids: Vec::new(),
            durations: Vec::new(),
            live_tracks: 0,
        });
        entry.track_ids.push(track_id.to_string());
        if let Some(d) = tags.duration_secs.filter(|&d| d > 0) {
            entry.durations.push(d);
        }
        if is_track_live {
            entry.live_tracks += 1;
        }
    }

    let mut out = HashMap::new();
    for bucket in buckets.into_values() {
        let count = bucket.track_ids.len();
        let median_duration = if bucket.durations.is_empty() {
            None
        } else {
            let mut sorted = bucket.durations.clone();
            sorted.sort_unstable();
            Some(sorted[sorted.len() / 2])
        };

        let name_looks_live = bucket
            .album_name
            .as_deref()
            .is_some_and(looks_like_live_album_or_folder)
            || bucket
                .folder_name
                .as_deref()
                .is_some_and(looks_like_live_album_or_folder);

        let is_live_album = name_looks_live
            || bucket.live_tracks >= 2
            || (count >= 3 && median_duration.is_some_and(|m| m >= 360));

        let ctx = LocalAlbumContext {
            album_name: bucket.album_name,
            folder_name: bucket.folder_name,
            track_count_in_group: count,
            median_duration_secs: median_duration,
            is_live_album,
            live_track_count_in_group: bucket.live_tracks,
        };

        for id in bucket.track_ids {
            out.insert(id, ctx.clone());
        }
    }

    out
}

/// Construit une `NormalizedQuery` propre (Unicode NFC, nettoyage complet, séparation
/// `Artiste principal` vs `Featurings`, sans jamais empiler featurings ni album dans `api_query`).
pub fn build_normalized_query(
    source_path: &Path,
    existing: &ExistingTrackTags,
    local_album_cohesion: Option<LocalAlbumContext>,
) -> NormalizedQuery {
    let raw_file_name = source_path
        .file_name()
        .map(|n| to_nfc(&n.to_string_lossy()))
        .unwrap_or_else(|| to_nfc(&source_path.to_string_lossy()));

    let cleaned_filename = clean_filename_stem_nfc(&raw_file_name);
    let (filename_artist, filename_title) = match split_artist_title(&cleaned_filename) {
        Some((artist, title)) => (Some(to_nfc(&artist)), Some(to_nfc(&title))),
        None => (None, None),
    };

    let clean_existing_artist = existing
        .artist
        .as_deref()
        .map(|s| clean_label_internal(s, false))
        .filter(|s| !s.is_empty() && !looks_like_dirty_tag(s) && !is_generic_artist_placeholder(s));

    let clean_existing_album_artist = existing
        .album_artist
        .as_deref()
        .map(|s| clean_label_internal(s, false))
        .filter(|s| !s.is_empty() && !looks_like_dirty_tag(s) && !is_generic_artist_placeholder(s));

    let clean_existing_album = existing
        .album
        .as_deref()
        .map(normalize_text_nfc)
        .filter(|s| !s.is_empty() && !looks_like_dirty_tag(s));

    let clean_existing_title = existing
        .title
        .as_deref()
        .filter(|s| !looks_like_dirty_tag(s))
        .map(clean_title_tag)
        .filter(|s| !s.is_empty());

    let (folder_artist, folder_album) = extract_folder_hints(source_path);
    let folder_artist = folder_artist.map(|s| to_nfc(&s));
    let folder_album = folder_album.map(|s| to_nfc(&s));

    let artist_raw = filename_artist
        .clone()
        .or(clean_existing_artist)
        .or(clean_existing_album_artist)
        .or(folder_artist);

    let full_title_hint = if filename_artist.is_some() {
        filename_title.unwrap_or(cleaned_filename)
    } else {
        clean_existing_title.unwrap_or(cleaned_filename)
    };

    let album_hint = clean_existing_album.or(folder_album);

    let (primary_artist, featured_artists, clean_title) =
        split_primary_and_featurings(artist_raw.as_deref(), &full_title_hint);

    // Requête API strictement allégée : Artiste principal + Titre nettoyé (sans featurings ni album)
    let api_query = match &primary_artist {
        Some(primary) => to_nfc(&collapse_spaces(&format!("{primary} {clean_title}"))),
        None => to_nfc(&collapse_spaces(&clean_title)),
    };

    let protected_keyword = detect_protected_keyword(&raw_file_name)
        .or_else(|| existing.title.as_deref().and_then(detect_protected_keyword))
        .or_else(|| detect_protected_keyword(&full_title_hint));

    let local_part_number = extract_part_number(&full_title_hint)
        .or_else(|| existing.title.as_deref().and_then(extract_part_number));

    // Contexte album local (fourni par le lot ou déduit de la piste seule)
    let effective_cohesion = local_album_cohesion.or_else(|| {
        let folder_name = source_path
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .map(normalize_text_nfc);
        let is_live = album_hint
            .as_deref()
            .is_some_and(looks_like_live_album_or_folder)
            || folder_name
                .as_deref()
                .is_some_and(looks_like_live_album_or_folder);
        if is_live {
            Some(LocalAlbumContext {
                album_name: album_hint.clone(),
                folder_name,
                track_count_in_group: 1,
                median_duration_secs: existing.duration_secs,
                is_live_album: true,
                live_track_count_in_group: usize::from(protected_keyword == Some("live")),
            })
        } else {
            None
        }
    });

    NormalizedQuery {
        primary_artist,
        featured_artists,
        clean_title,
        full_title_hint,
        album_hint,
        api_query,
        protected_keyword,
        duration_secs: existing.duration_secs,
        local_part_number,
        local_album_cohesion: effective_cohesion,
    }
}

/// Construit une `NormalizedQuery` à partir d'une saisie libre (barre de recherche rapide UI).
pub fn build_freeform_normalized_query(
    raw_query: &str,
    duration_secs: Option<u64>,
) -> NormalizedQuery {
    let cleaned = clean_query_string(raw_query);
    let (raw_artist, full_title_hint) = match split_artist_title(&cleaned) {
        Some((a, t)) => (Some(a), t),
        None => (None, cleaned.clone()),
    };

    let (primary_artist, featured_artists, clean_title) =
        split_primary_and_featurings(raw_artist.as_deref(), &full_title_hint);

    let api_query = match &primary_artist {
        Some(primary) => to_nfc(&collapse_spaces(&format!("{primary} {clean_title}"))),
        None => to_nfc(&collapse_spaces(&clean_title)),
    };

    let protected_keyword = detect_protected_keyword(&cleaned);
    let local_part_number = extract_part_number(&full_title_hint);

    NormalizedQuery {
        primary_artist,
        featured_artists,
        clean_title,
        full_title_hint,
        album_hint: None,
        api_query,
        protected_keyword,
        duration_secs,
        local_part_number,
        local_album_cohesion: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_nfd_unicode_to_nfc_on_input_and_output() {
        // "Dégâts" encodé en NFD (macOS APFS/HFS+) : e + U+0301, a + U+0302
        let nfd = "De\u{0301}ga\u{0302}ts";
        let nfc = "Dégâts";
        assert_ne!(nfd.chars().count(), nfc.chars().count());
        assert_eq!(to_nfc(nfd), nfc);

        let parsed = build_normalized_query(
            Path::new(&format!("/Music/14. Shay - {nfd} ✨ (CLIP) @label Prod. By XYZ.mp3")),
            &ExistingTrackTags::default(),
            None,
        );
        assert_eq!(parsed.primary_artist.as_deref(), Some("Shay"));
        assert_eq!(parsed.clean_title, nfc);
        assert_eq!(parsed.api_query, "Shay Dégâts");
        assert_eq!(parsed.api_query, to_nfc(&parsed.api_query));
    }

    #[test]
    fn cleans_prefixes_tildes_emojis_handles_clip_prod_by_and_underscores() {
        assert_eq!(clean_filename_stem_nfc("008 - Pause_Menu.mp3"), "Pause Menu");
        assert_eq!(clean_filename_stem_nfc("14. ~ Dégâts ~ ✨ (CLIP).mp3"), "Dégâts");
        assert_eq!(
            clean_filename_stem_nfc("1-45. Cave_Dungeon ✨ @nintendo Prod. By Koji Kondo.mp3"),
            "Cave Dungeon"
        );
        assert_eq!(
            clean_filename_stem_nfc("12 Choque.mp3"),
            "Choque"
        );
        // Préservation des années et identifiants alphanumériques
        assert_eq!(clean_filename_stem_nfc("1999 - Prince.mp3"), "1999 - Prince");
        assert_eq!(clean_filename_stem_nfc("1T1 - Track.mp3"), "1T1 - Track");
    }

    #[test]
    fn separates_primary_artist_from_featurings_and_excludes_album_from_api_query() {
        let existing = ExistingTrackTags {
            title: Some("Chulo pt.2 (feat. Tokischa & Young Miko)".to_string()),
            artist: Some("Bad Gyal feat. Tokischa, Young Miko".to_string()),
            album: Some("La Joia (Deluxe Edition)".to_string()),
            duration_secs: Some(219),
            ..Default::default()
        };
        let q = build_normalized_query(Path::new("/Downloads/04_Chulo.mp3"), &existing, None);
        assert_eq!(q.primary_artist.as_deref(), Some("Bad Gyal"));
        assert_eq!(q.featured_artists, vec!["Tokischa", "Young Miko"]);
        assert_eq!(q.clean_title, "Chulo pt.2");
        assert_eq!(q.album_hint.as_deref(), Some("La Joia (Deluxe Edition)"));
        assert_eq!(q.api_query, "Bad Gyal Chulo pt.2");
        assert!(!q.api_query.contains("Tokischa"));
        assert!(!q.api_query.contains("La Joia"));
    }

    #[test]
    fn extracts_part_numbers_distinguishing_part_i_from_pt_2() {
        let p1 = extract_part_number("Track (Part I)").expect("part 1");
        let p2 = extract_part_number("Track Pt. 2").expect("part 2");
        let p2_compact = extract_part_number("Chulo pt.2").expect("pt.2");
        assert_eq!(p1.number, 1);
        assert_eq!(p2.number, 2);
        assert_eq!(p2_compact.number, 2);
        assert_ne!(p1.number, p2.number);
    }

    #[test]
    fn rejects_garbage_genres_including_genre_inconnu() {
        assert_eq!(clean_genre(Some("Genre Inconnu")), None);
        assert_eq!(clean_genre(Some("  genre inconnu  ")), None);
        assert_eq!(clean_genre(Some("Unknown Genre")), None);
        assert_eq!(clean_genre(Some("Inconnu")), None);
        assert_eq!(clean_genre(Some("(255)")), None);
        assert_eq!(clean_genre(Some("Latino")), Some("Latin".to_string()));
        assert_eq!(clean_genre(Some("Variété française")), Some("French Pop".to_string()));
    }
}
