//! Règles métier strictes de tagging (SPECIFICATIONS.md §4.1 & §4.3 — Phase 1) :
//! - Featurings exclusivement dans le titre (`TIT2` : `Titre (feat. Artiste B)`),
//!   jamais dans `Artist` (`TPE1`), avec mentions de version/remix placées après.
//! - `Album Artist` (`TPE2`) toujours renseigné (artiste principal nettoyé ou `Various Artists` + compilation).
//! - Séparation stricte dans `TALB` : Album studio sans suffixe, EP avec ` - EP`, Single avec ` - Single`
//!   (et jamais d'album vide : repli automatique `<Titre nettoyé> - Single`).
//! - Multi-disques : `Disc Number` et `Disc Total` conservés (`1/2`, `2/2`).
//! - Mots-clés intouchables : empêcher Apple Music d'écraser une version alternative.

use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;

use crate::models::{ExistingTrackTags, MetadataSource, TrackMetadata};

pub const PROTECTED_KEYWORDS: &[&str] = &[
    "work tape",
    "worktape",
    "sped up",
    "slowed",
    "nightcore",
    "remix",
    "mashup",
    "acapella",
    "a cappella",
    "instrumental",
    "acoustic",
    "alternate",
    "unreleased",
    "demo",
    "live",
    "piano",
    "reverb",
    "chopped",
    "edit",
    "version",
    "mix",
    "alt",
    "vip",
];

pub const DIRTY_TAG_PATTERNS: &[&str] = &[
    "mediahuman",
    "free-mp3",
    "y2mate",
    "mp3juices",
    "soundcloud downloader",
    "youtube-dl",
    "yt-dlp",
    "http://",
    "https://",
    "www.",
];

pub const GENERIC_FOLDER_NAMES: &[&str] = &[
    "downloads",
    "telechargements",
    "music",
    "musique",
    "my music",
    "ma musique",
    "desktop",
    "bureau",
    "documents",
    "mes documents",
    "users",
    "utilisateurs",
    "home",
    "volumes",
    "tmp",
    "temp",
    "var",
    "private",
    "library",
    "bibliotheque",
    "applications",
    "public",
    "shared",
    "partage",
    "icloud drive",
    "tagcrate export",
    "tagcrate",
    "tagmaster dj export",
    "tagmaster dj",
    "export",
    "exports",
    "import",
    "imports",
    "inbox",
    "unsorted",
    "misc",
    "divers",
    "audio",
    "songs",
    "tracks",
    "mp3",
    "flac",
    "wav",
    "new folder",
    "nouveau dossier",
    "untitled folder",
    "dossier sans titre",
    "media",
    "itunes",
    "apple music",
    "all music",
    "musiques",
    "download",
    "m4a",
    "vrac",
    "unknown",
    "unknown artist",
    "unknown album",
    "various",
    "various artists",
    "compilation",
    "compilations",
];

/// Préfixe (après normalisation) des dossiers générés par `MediaHuman` (ex. `MediaHuman_Download_juju`).
const GENERIC_FOLDER_PREFIXES: &[&str] = &["mediahuman"];

/// Indique si un nom de dossier (déjà normalisé via `normalize_for_match`) est générique / vrac
/// et ne doit jamais être injecté dans une requête d'identification.
pub fn is_generic_folder_name(normalized: &str) -> bool {
    GENERIC_FOLDER_NAMES.contains(&normalized)
        || GENERIC_FOLDER_PREFIXES
            .iter()
            .any(|prefix| normalized.starts_with(prefix))
}

const GENERIC_ARTIST_PLACEHOLDERS: &[&str] = &[
    "various artists",
    "multi interpretes",
    "compilation",
    "unknown",
    "unknown artist",
    "artiste inconnu",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedTrackQuery {
    pub artist_hint: Option<String>,
    pub title_hint: String,
    pub album_hint: Option<String>,
    pub search_term: String,
}

#[derive(Debug, Clone)]
pub struct RawMetadataInput {
    pub title: String,
    pub artist: String,
    pub collection_artist: Option<String>,
    pub album: Option<String>,
    pub track_number: Option<u32>,
    pub track_total: Option<u32>,
    pub disc_number: Option<u32>,
    pub disc_total: Option<u32>,
    pub year: Option<u32>,
    pub genre: Option<String>,
    pub artwork_url: Option<String>,
    pub is_compilation: bool,
    pub source: MetadataSource,
}

fn whitespace_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\s+").expect("valid whitespace regex"))
}

fn leading_track_num_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)^\s*(?:(?:track|piste)\s+)?(?:[\(\[]\s*(?:\d{1,2}\s*[-.]\s*)?\d{1,3}\s*[\)\]]\s*(?:[-._–—]\s*|\s+)|(?:\d{1,2}\s*[-.]\s*)?\d{1,3}(?:\s*[-._–—)\]]\s*|\s+))",
        )
        .expect("valid track prefix regex")
    })
}

fn noise_brackets_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)[\(\[](?:official\s*(?:music\s*)?(?:video|audio|lyric\s*video|visualizer)|clip\s*officiel|audio\s*officiel|vid[ée]o\s*officielle|lyrics?|paroles|audio|(?:full\s*)?hd|hq|4k|320\s*kbps|explicit|clean|music\s*video|visualizer|exclus?|tiktok|prod\.?(?:\s+by)?\s+[^\)\]]+)[\)\]]",
        )
        .expect("valid noise regex")
    })
}

fn leading_unreleased_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^\s*[!¡]*\s*(?:unreleased|exclus?)\s*(?:[-–—:]\s*|\s+)")
            .expect("valid leading unreleased regex")
    })
}

fn disc_folder_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^(?:cd|disc|disk|disque)\s*\d+$").expect("valid disc regex"))
}

fn title_feat_paren_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\s*[\(\[]\s*(?:feat\.?|ft\.?|featuring|with)\s+([^\)\]]+)[\)\]]")
            .expect("valid title paren feat regex")
    })
}

fn title_feat_bare_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\s+(?:feat\.?|ft\.?|featuring)\s+([^\(\)\[\]]+)")
            .expect("valid title bare feat regex")
    })
}

fn artist_feat_paren_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^(.+?)\s*[\(\[]\s*(?:feat\.?|ft\.?|featuring|with)\s+([^\)\]]+)[\)\]]\s*$")
            .expect("valid artist paren feat regex")
    })
}

fn artist_feat_bare_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^(.+?)\s+(?:feat\.?|ft\.?|featuring|with)\s+(.+)$")
            .expect("valid artist bare feat regex")
    })
}

fn feat_separator_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:\s*[,&;+]\s*|\s+(?:and|et|feat\.?|ft\.?|featuring|with)\s+)")
            .expect("valid feat separator regex")
    })
}

fn trailing_paren_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\s*([\(\[][^\(\)\[\]]+[\)\]])\s*$").expect("valid trailing paren regex")
    })
}

fn ep_suffix_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:\s*[-–—]\s*ep|\s*[\(\[]\s*ep\s*[\)\]])+\s*$")
            .expect("valid ep suffix regex")
    })
}

fn single_suffix_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:\s*[-–—]\s*single|\s*[\(\[]\s*single\s*[\)\]])+\s*$")
            .expect("valid single suffix regex")
    })
}

fn collapse_spaces(input: &str) -> String {
    whitespace_re().replace_all(input.trim(), " ").into_owned()
}

/// Harmonise apostrophes typographiques et espaces insécables.
pub fn normalize_apostrophes(input: &str) -> String {
    input
        .chars()
        .map(|c| match c {
            '’' | '‘' | 'ʼ' | '´' | '`' => '\'',
            '\u{00A0}' => ' ',
            other => other,
        })
        .collect()
}

fn fold_latin_chars(input: &str) -> String {
    let normalized = normalize_apostrophes(input).to_lowercase();
    let mut folded = String::with_capacity(normalized.len());
    for ch in normalized.chars() {
        match ch {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => folded.push('a'),
            'ç' => folded.push('c'),
            'è' | 'é' | 'ê' | 'ë' => folded.push('e'),
            'ì' | 'í' | 'î' | 'ï' => folded.push('i'),
            'ñ' => folded.push('n'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => folded.push('o'),
            'ù' | 'ú' | 'û' | 'ü' => folded.push('u'),
            'ý' | 'ÿ' => folded.push('y'),
            'œ' => folded.push_str("oe"),
            'æ' => folded.push_str("ae"),
            'ß' => folded.push_str("ss"),
            other => folded.push(other),
        }
    }
    folded
}

/// Normalise une chaîne pour la comparaison floue (casse, accents, apostrophes, espaces).
pub fn normalize_for_match(input: &str) -> String {
    fold_latin_chars(input)
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

const MUSICAL_NUMBER_QUALIFIERS: &[&str] = &[
    "pt", "part", "vol", "v", "ver", "version", "no", "n", "cd", "disc", "disk", "act", "chapter",
    "remix", "mix", "edit", "ep",
];

fn copy_word_suffix_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\s*(?:[-–—]\s*)?(?:copy|copie)(?:\s*\d{1,2})?\s*$")
            .expect("valid copy suffix regex")
    })
}

fn paren_copy_suffix_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\s*\(\d{1,2}\)\s*$").expect("valid paren copy suffix regex"))
}

fn double_underscore_copy_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"__+\d{1,2}\s*$").expect("valid double underscore copy regex"))
}

fn mac_copy_suffix_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)__+mac(?:\s*\d{1,2})?\s*$").expect("valid mac copy suffix regex"))
}

fn single_underscore_copy_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"_\d{1,2}\s*$").expect("valid single underscore copy regex"))
}

/// Supprime les suffixes techniques de doublons en fin de libellé (`__2`, `__mac`, `_1`, `(1)`,
/// `(2)`, ` - Copy`, ` copie`) tout en préservant les mentions musicales légitimes (`pt. 2`,
/// `Part 2`, `Vol. 2`, `v2`, `Remix 2`, `Chulo_pt_2`).
pub fn strip_duplicate_copy_suffix(input: &str) -> String {
    let mut current = input.trim_end().to_string();

    loop {
        let mut next = current.clone();

        if let Some(m) = copy_word_suffix_re().find(&next) {
            let candidate = next[..m.start()].trim_end();
            if !candidate.is_empty() {
                next = candidate.to_string();
            }
        } else if let Some(m) = paren_copy_suffix_re().find(&next) {
            let candidate = next[..m.start()].trim_end();
            if !candidate.is_empty() {
                next = candidate.to_string();
            }
        } else if let Some(m) = mac_copy_suffix_re().find(&next) {
            let candidate = next[..m.start()].trim_end();
            if !candidate.is_empty() {
                next = candidate.to_string();
            }
        } else if let Some(m) = double_underscore_copy_re().find(&next) {
            let candidate = next[..m.start()].trim_end();
            if !candidate.is_empty() {
                next = candidate.to_string();
            }
        } else if let Some(m) = single_underscore_copy_re().find(&next) {
            let prefix = next[..m.start()].trim_end();
            let prev_word = prefix
                .rsplit(|c: char| c.is_whitespace() || matches!(c, '_' | '-' | '/' | '(' | '['))
                .next()
                .unwrap_or("")
                .trim_end_matches('.')
                .to_ascii_lowercase();

            if !prefix.is_empty() && !MUSICAL_NUMBER_QUALIFIERS.contains(&prev_word.as_str()) {
                next = prefix.to_string();
            }
        }

        if next == current {
            break;
        }
        current = next;
    }

    current
}

/// Nettoie un libellé de piste (titre ou nom sans extension) en supprimant numérotation,
/// suffixes de doublons (`__2`, `(1)`, ` - Copy`) et mentions parasites (`Official Audio`, `HD`, `Lyrics`)
/// sans toucher aux mots-clés protégés ni aux mentions musicales (`pt. 2`, `Vol. 2`, `v2`).
pub fn clean_track_label(raw: &str) -> String {
    let normalized = normalize_apostrophes(raw);
    let without_noise = noise_brackets_re().replace_all(&normalized, " ");
    let without_copy = strip_duplicate_copy_suffix(&without_noise);
    let without_underscores = without_copy.replace('_', " ");
    let without_unreleased = if let Some(m) = leading_unreleased_re().find(&without_underscores)
        && !without_underscores[m.end()..].trim().is_empty()
    {
        &without_underscores[m.end()..]
    } else {
        without_underscores.as_str()
    };
    let without_prefix = leading_track_num_re().replace(without_unreleased, "");
    let cleaned = collapse_spaces(&without_prefix);
    if cleaned.is_empty() {
        collapse_spaces(&without_underscores)
    } else {
        cleaned
    }
}

/// Nettoie un nom de fichier audio après retrait de son extension.
pub fn clean_filename_stem(file_name: &str) -> String {
    let stem = file_name
        .rsplit_once('.')
        .map(|(base, _)| base)
        .unwrap_or(file_name);
    clean_track_label(stem)
}

pub fn split_artist_title(input: &str) -> Option<(String, String)> {
    for sep in [" - ", " – ", " — "] {
        if let Some((left, right)) = input.split_once(sep) {
            let artist = collapse_spaces(left);
            let title = collapse_spaces(right);
            if !artist.is_empty() && !title.is_empty() {
                return Some((artist, title));
            }
        }
    }
    None
}

fn is_generic_artist_placeholder(value: &str) -> bool {
    let norm = normalize_for_match(value);
    norm.is_empty() || GENERIC_ARTIST_PLACEHOLDERS.contains(&norm.as_str())
}

/// Extrait des indices `(artiste, album)` depuis les dossiers parents en ignorant
/// les dossiers génériques (`Downloads`, `Téléchargements`, `Music`, `Desktop`, etc.).
pub fn extract_folder_hints(source_path: &Path) -> (Option<String>, Option<String>) {
    let mut usable: Vec<String> = Vec::with_capacity(2);
    let mut current = source_path.parent();

    for _ in 0..4 {
        let Some(dir) = current else {
            break;
        };
        let Some(raw_name) = dir.file_name().and_then(|n| n.to_str()) else {
            break;
        };

        let trimmed = raw_name.trim();
        if disc_folder_re().is_match(trimmed) {
            current = dir.parent();
            continue;
        }

        let parent_is_user_root = dir
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .map(|p| matches!(normalize_for_match(p).as_str(), "users" | "utilisateurs" | "home"))
            .unwrap_or(false);

        let norm = normalize_for_match(trimmed);
        if norm.is_empty() || parent_is_user_root || is_generic_folder_name(&norm) {
            break;
        }

        let cleaned_dir = collapse_spaces(&normalize_apostrophes(&trimmed.replace('_', " ")));
        if !cleaned_dir.is_empty() {
            usable.push(cleaned_dir);
            if usable.len() == 2 {
                break;
            }
        }

        current = dir.parent();
    }

    match usable.as_slice() {
        [closest, second, ..] => (Some(second.clone()), Some(closest.clone())),
        [single] => {
            if let Some((left, right)) = split_artist_title(single) {
                (Some(left), Some(right))
            } else {
                (Some(single.clone()), None)
            }
        }
        [] => (None, None),
    }
}

fn audio_ext_suffix_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\.(?:mp3|m4a|aac|flac|wav|ogg|aiff|alac|opus|wma)$")
            .expect("valid audio ext suffix regex")
    })
}

fn protected_keyword_regexes() -> &'static [(&'static str, Regex)] {
    static RE_LIST: OnceLock<Vec<(&'static str, Regex)>> = OnceLock::new();
    RE_LIST.get_or_init(|| {
        PROTECTED_KEYWORDS
            .iter()
            .map(|&kw| {
                let pattern = format!(r"(?i)(?:^|[^a-z0-9]){}(?:$|[^a-z0-9])", regex::escape(kw));
                let re = Regex::new(&pattern).expect("valid protected keyword regex");
                (kw, re)
            })
            .collect()
    })
}

/// Règles contextuelles pour les mots-clés ambigus (`live`, `piano`, `version`, `mix`, `edit`, `alt`)
/// afin d'éviter les faux positifs sur des titres studio légitimes (`Live to Tell`, `Piano Man`,
/// `Live Your Life`, `Alt-J`, `Version of Me`).
fn context_sensitive_rules() -> &'static [(&'static str, Regex)] {
    static RULES: OnceLock<Vec<(&'static str, Regex)>> = OnceLock::new();
    RULES.get_or_init(|| {
        vec![
            (
                "live",
                Regex::new(
                    r"(?i)(?:[-–—~|]\s*live\s*$|\blive\s+(?:at|from|in|on|version|session|sessions|concert|tour|recording|performance|acoustic|piano|lounge|unplugged)\b)",
                )
                .expect("valid live context regex"),
            ),
            (
                "piano",
                Regex::new(
                    r"(?i)(?:[-–—~|]\s*piano\s*$|\bpiano\s+(?:version|demo|mix|edit|cover|ballad|acoustic|instrumental|session|rendition|solo)\b|\b(?:acoustic|stripped|live)\s+piano\b)",
                )
                .expect("valid piano context regex"),
            ),
            (
                "edit",
                Regex::new(
                    r"(?i)(?:[-–—~|]\s*edit\s*$|\b(?:radio|club|extended|clean|dirty|single|album|video|short|dj|festival|vip|fan|mashup|intro|outro)\s+edit\b)",
                )
                .expect("valid edit context regex"),
            ),
            (
                "mix",
                Regex::new(
                    r"(?i)(?:[-–—~|]\s*mix\s*$|\b(?:club|extended|original|radio|dub|vocal|dance|alternate|alt|dj|festival|vip|instrumental|acapella|album|single|demo|rough|early|final|master)\s+mix\b)",
                )
                .expect("valid mix context regex"),
            ),
            (
                "version",
                Regex::new(
                    r"(?i)(?:[-–—~|]\s*version\s*$|\b(?:extended|acoustic|piano|live|demo|alternate|alt|stripped|orchestral|unplugged|instrumental|acapella|radio|clean|explicit|single|album|deluxe|bonus|spanish|french|english|japanese|korean|taylor'?s|slowed|sped\s+up|nightcore|chopped|remix)\s+version\b)",
                )
                .expect("valid version context regex"),
            ),
            (
                "alt",
                Regex::new(
                    r"(?i)(?:[-–—~|]\s*alt\s*$|\balt\.?\s+(?:version|mix|edit|demo|take|outro|intro)\b)",
                )
                .expect("valid alt context regex"),
            ),
        ]
    })
}

fn is_context_sensitive_keyword(kw: &str) -> bool {
    matches!(kw, "live" | "piano" | "version" | "mix" | "edit" | "alt")
}

fn matches_protected_keyword(
    stem_lower: &str,
    bracketed_segments: &[&str],
    kw: &str,
    word_re: &Regex,
) -> bool {
    if !is_context_sensitive_keyword(kw) {
        return word_re.is_match(stem_lower);
    }

    // 1. Entre parenthèses `(...)` ou crochets `[...]`
    if bracketed_segments.iter().any(|seg| word_re.is_match(seg)) {
        return true;
    }

    // 2. En suffixe après `-`/`~`/`|` ou en forme explicite (`Live from`, `Piano Demo`, `Radio Edit`, etc.)
    context_sensitive_rules()
        .iter()
        .find(|(k, _)| *k == kw)
        .is_some_and(|(_, re)| re.is_match(stem_lower))
}

/// Canonise les alias de variantes protégées pour la comparaison (`worktape` -> `work tape`,
/// `alt` -> `alternate`, `a cappella` -> `acapella`).
pub fn canonical_protected_keyword(kw: &'static str) -> &'static str {
    match kw {
        "worktape" => "work tape",
        "alt" => "alternate",
        "a cappella" => "acapella",
        other => other,
    }
}

/// Retourne le premier mot-clé intouchable détecté (avec limites de mots et garde-fous
/// contextuels pour éviter les faux positifs comme "Deliver", "Live to Tell" ou "Piano Man").
pub fn detect_protected_keyword(input: &str) -> Option<&'static str> {
    let lower = normalize_apostrophes(input).to_lowercase();
    let stem = audio_ext_suffix_re().replace(lower.trim(), "");
    let bracketed: Vec<&str> = bracketed_segment_re()
        .find_iter(&stem)
        .map(|m| m.as_str())
        .collect();

    for (kw, re) in protected_keyword_regexes() {
        if matches_protected_keyword(&stem, &bracketed, kw, re) {
            return Some(*kw);
        }
    }
    None
}

/// Retourne tous les marqueurs de variante protégée canonisés présents dans la chaîne,
/// triés et dédupliqués (utile pour isoler `Demo` vs `Studio` vs `Live` vs `Instrumental`).
pub fn detect_all_protected_keywords(input: &str) -> Vec<&'static str> {
    let lower = normalize_apostrophes(input).to_lowercase();
    let stem = audio_ext_suffix_re().replace(lower.trim(), "");
    let bracketed: Vec<&str> = bracketed_segment_re()
        .find_iter(&stem)
        .map(|m| m.as_str())
        .collect();

    let mut found: Vec<&'static str> = Vec::new();
    for (kw, re) in protected_keyword_regexes() {
        if matches_protected_keyword(&stem, &bracketed, kw, re) {
            let canon = canonical_protected_keyword(kw);
            if !found.contains(&canon) {
                found.push(canon);
            }
        }
    }
    found.sort_unstable();
    found
}

fn bracketed_segment_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"[\(\[][^\(\)\[\]]+[\)\]]").expect("valid bracketed segment regex")
    })
}

/// Extrait les segments entre `()` ou `[]` contenant au moins un marqueur de variante protégée
/// (ex. `(Demo)`, `[Work Tape]`, `(Alternate Mix)`, `(Unreleased)`).
pub fn extract_protected_variant_segments(input: &str) -> Vec<String> {
    let mut segments = Vec::new();
    for m in bracketed_segment_re().find_iter(input) {
        let seg = m.as_str().trim();
        if detect_protected_keyword(seg).is_some() {
            segments.push(seg.to_string());
        }
    }
    segments
}

pub fn contains_protected_keyword(input: &str) -> bool {
    detect_protected_keyword(input).is_some()
}

pub fn looks_like_dirty_tag(value: &str) -> bool {
    let lower = value.to_lowercase();
    DIRTY_TAG_PATTERNS.iter().any(|p| lower.contains(p))
}

/// Construit une requête de recherche enrichie à partir du nom de fichier, des tags
/// existants (`artist`, `album_artist`, `album`, `title`) et des dossiers parents.
pub fn build_search_query(source_path: &Path, existing: &ExistingTrackTags) -> ParsedTrackQuery {
    let file_name = source_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| source_path.to_string_lossy().into_owned());

    let cleaned_filename = clean_filename_stem(&file_name);
    let (filename_artist, filename_title) = match split_artist_title(&cleaned_filename) {
        Some((artist, title)) => (Some(artist), Some(title)),
        None => (None, None),
    };

    let clean_existing_artist = existing
        .artist
        .as_deref()
        .map(|s| collapse_spaces(&normalize_apostrophes(s)))
        .filter(|s| !s.is_empty() && !looks_like_dirty_tag(s) && !is_generic_artist_placeholder(s));

    let clean_existing_album_artist = existing
        .album_artist
        .as_deref()
        .map(|s| collapse_spaces(&normalize_apostrophes(s)))
        .filter(|s| !s.is_empty() && !looks_like_dirty_tag(s) && !is_generic_artist_placeholder(s));

    let clean_existing_album = existing
        .album
        .as_deref()
        .map(|s| collapse_spaces(&normalize_apostrophes(s)))
        .filter(|s| !s.is_empty() && !looks_like_dirty_tag(s));

    let clean_existing_title = existing
        .title
        .as_deref()
        .filter(|s| !looks_like_dirty_tag(s))
        .map(clean_track_label)
        .filter(|s| !s.is_empty());

    let (folder_artist, folder_album) = extract_folder_hints(source_path);

    let artist_raw = filename_artist
        .clone()
        .or(clean_existing_artist)
        .or(clean_existing_album_artist)
        .or(folder_artist);

    let title_hint = if filename_artist.is_some() {
        filename_title.unwrap_or(cleaned_filename)
    } else {
        clean_existing_title.unwrap_or(cleaned_filename)
    };

    let album_hint = clean_existing_album.or(folder_album);

    let artist_hint = artist_raw
        .as_deref()
        .map(extract_primary_artist)
        .filter(|s| !s.is_empty());

    let base_title = {
        let stripped = strip_feat_from_title(&title_hint);
        if stripped.is_empty() {
            title_hint.clone()
        } else {
            stripped
        }
    };

    let search_term = match &artist_hint {
        Some(primary) => collapse_spaces(&format!("{primary} {base_title}")),
        None => base_title,
    };

    ParsedTrackQuery {
        artist_hint,
        title_hint,
        album_hint,
        search_term,
    }
}

pub fn strip_feat_from_title(title: &str) -> String {
    let without_paren = title_feat_paren_re().replace_all(title, " ");
    let without_bare = title_feat_bare_re().replace_all(&without_paren, " ");
    collapse_spaces(&without_bare)
}

/// Normalise les principaux genres musicaux (notamment renvoyés en français par Apple Music FR)
/// vers leurs équivalents anglais unifiés afin d'éviter l'éclatement des bibliothèques DJ.
pub fn normalize_genre_to_english(raw: &str) -> String {
    let collapsed = collapse_spaces(&normalize_apostrophes(raw));
    if collapsed.is_empty() {
        return String::new();
    }

    let key = collapse_spaces(&fold_latin_chars(&collapsed));
    match key.as_str() {
        "hip-hop/rap"
        | "hip hop/rap"
        | "hip-hop / rap"
        | "hip hop / rap"
        | "rap/hip-hop"
        | "rap / hip-hop"
        | "rap"
        | "rap francais"
        | "hip-hop francais"
        | "hip hop francais" => "Hip-Hop/Rap".to_string(),
        "variete francaise"
        | "chanson francaise"
        | "chanson en francais"
        | "chanson"
        | "pop francaise"
        | "french pop" => "French Pop".to_string(),
        "pop" | "musique pop" => "Pop".to_string(),
        "r&b/soul"
        | "r&b / soul"
        | "soul/r&b"
        | "soul / r&b"
        | "r&b contemporain"
        | "r&b" => "R&B/Soul".to_string(),
        "electronique"
        | "musique electronique"
        | "electro"
        | "electronic" => "Electronic".to_string(),
        "dance" | "musique dance" => "Dance".to_string(),
        "musique latine" | "musiques latines" | "latino" | "latin" => "Latin".to_string(),
        "afro pop" | "afro-pop" | "afropop" => "Afro-Pop".to_string(),
        "afrobeat" | "afrobeats" => "Afrobeats".to_string(),
        "alternatif" | "musique alternative" | "alternative" => "Alternative".to_string(),
        "rock" | "rock francais" => "Rock".to_string(),
        "metal" | "heavy metal" => "Metal".to_string(),
        "musique classique" | "classique" | "classical" => "Classical".to_string(),
        "bande originale"
        | "bandes originales"
        | "musique de film"
        | "musiques de films"
        | "soundtrack" => "Soundtrack".to_string(),
        "musiques du monde" | "musique du monde" | "worldwide" => "Worldwide".to_string(),
        "musique pour enfants" | "chanson pour enfants" | "enfants" => {
            "Children's Music".to_string()
        }
        "musique de noel" | "noel" | "holiday" => "Holiday".to_string(),
        "comedie" | "humour" | "comedy" => "Comedy".to_string(),
        "jazz" => "Jazz".to_string(),
        "reggae" => "Reggae".to_string(),
        "blues" => "Blues".to_string(),
        "country" => "Country".to_string(),
        _ => collapsed,
    }
}

fn split_artist_feat(artist: &str) -> (String, Vec<String>) {
    let mut main = collapse_spaces(artist);
    let mut feats: Vec<String> = Vec::new();

    loop {
        if let Some(caps) = artist_feat_paren_re().captures(&main.clone()) {
            let left = collapse_spaces(caps.get(1).map(|m| m.as_str()).unwrap_or(&main));
            let right = collapse_spaces(caps.get(2).map(|m| m.as_str()).unwrap_or(""));
            if !left.is_empty() {
                main = left;
            }
            if !right.is_empty() {
                feats.push(right);
            }
        } else if let Some(caps) = artist_feat_bare_re().captures(&main.clone()) {
            let left = collapse_spaces(caps.get(1).map(|m| m.as_str()).unwrap_or(&main));
            let right = collapse_spaces(caps.get(2).map(|m| m.as_str()).unwrap_or(""));
            if !left.is_empty() {
                main = left;
            }
            if !right.is_empty() {
                feats.push(right);
            }
        } else {
            break;
        }
    }

    (main, feats)
}

fn extract_title_feats(title: &str) -> (String, Vec<String>) {
    let mut current = collapse_spaces(title);
    let mut feats: Vec<String> = Vec::new();

    for caps in title_feat_paren_re().captures_iter(&current) {
        if let Some(m) = caps.get(1) {
            let f = collapse_spaces(m.as_str());
            if !f.is_empty() {
                feats.push(f);
            }
        }
    }
    current = collapse_spaces(&title_feat_paren_re().replace_all(&current, " "));

    for caps in title_feat_bare_re().captures_iter(&current) {
        if let Some(m) = caps.get(1) {
            let f = collapse_spaces(m.as_str());
            if !f.is_empty() {
                feats.push(f);
            }
        }
    }
    current = collapse_spaces(&title_feat_bare_re().replace_all(&current, " "));

    (current, feats)
}

fn normalize_and_dedup_feat_list(raw_chunks: &[String], primary_artist: &str) -> Option<String> {
    let primary_norm = normalize_for_match(primary_artist);
    let mut seen: Vec<String> = Vec::new();
    let mut unique: Vec<String> = Vec::new();

    for chunk in raw_chunks {
        let cleaned = collapse_spaces(chunk)
            .trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | '-' | ',' | ';'))
            .trim()
            .to_string();
        if cleaned.is_empty() {
            continue;
        }

        for part in feat_separator_re().split(&cleaned) {
            let candidate = collapse_spaces(part)
                .trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | '-' | ',' | ';'))
                .trim()
                .to_string();
            let norm = normalize_for_match(&candidate);
            if norm.is_empty() || norm == primary_norm || seen.contains(&norm) {
                continue;
            }
            seen.push(norm);
            unique.push(candidate);
        }
    }

    match unique.len() {
        0 => None,
        1 => Some(unique[0].clone()),
        2 => Some(format!("{} & {}", unique[0], unique[1])),
        _ => {
            let last = unique.last().cloned().unwrap_or_default();
            let head = unique[..unique.len() - 1].join(", ");
            Some(format!("{head} & {last}"))
        }
    }
}

const VERSION_MENTION_TOKENS: &[&str] = &[
    "remix",
    "mix",
    "edit",
    "version",
    "ver",
    "live",
    "acoustic",
    "instrumental",
    "sped up",
    "slowed",
    "reverb",
    "nightcore",
    "chopped",
    "mashup",
    "remaster",
    "remastered",
    "piano",
    "stripped",
    "demo",
    "vip",
    "dub",
    "acapella",
    "a cappella",
    "radio",
    "club",
    "extended",
    "original",
    "unplugged",
    "orchestral",
    "deluxe",
    "bonus",
    "session",
    "alternate",
    "alt",
    "rework",
    "bootleg",
    "flip",
    "cover",
    "explicit",
    "clean",
    "mono",
    "stereo",
];

fn is_version_or_remix_mention(group: &str) -> bool {
    let inner = group
        .trim()
        .trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']'));
    let norm = normalize_for_match(inner);
    if norm.is_empty() {
        return false;
    }
    let words: Vec<&str> = norm.split_whitespace().collect();
    VERSION_MENTION_TOKENS.iter().any(|&kw| {
        if kw.contains(' ') {
            norm.contains(kw)
        } else {
            words.contains(&kw)
        }
    })
}

fn split_trailing_version_tags(title: &str) -> (String, Vec<String>) {
    let mut base = collapse_spaces(title);
    let mut trailing: Vec<String> = Vec::new();

    while let Some(caps) = trailing_paren_re().captures(&base.clone()) {
        let Some(m) = caps.get(1) else {
            break;
        };
        let group = m.as_str().trim();
        if !is_version_or_remix_mention(group) {
            break;
        }
        let prefix = collapse_spaces(&base[..caps.get(0).map(|x| x.start()).unwrap_or(base.len())]);
        if prefix.is_empty() {
            break;
        }
        trailing.push(group.to_string());
        base = prefix;
    }

    trailing.reverse();
    (base, trailing)
}

pub fn extract_primary_artist(artist: &str) -> String {
    let (without_feat, _) = split_artist_feat(artist);
    let trimmed = collapse_spaces(&without_feat);

    // Si plusieurs artistes séparés par ", " ou " & ", verrouiller sur l'artiste principal unique
    for sep in [", ", " & ", " x ", " X ", " / "] {
        if let Some((first, _)) = trimmed.split_once(sep) {
            let candidate = collapse_spaces(first);
            if !candidate.is_empty() {
                return candidate;
            }
        }
    }

    trimmed
}

pub fn is_compilation_artist_value(value: &str) -> bool {
    matches!(
        normalize_for_match(value).as_str(),
        "various artists"
            | "various"
            | "multi interpretes"
            | "multi artistes"
            | "compilation"
            | "va"
            | "v a"
            | "divers"
    )
}

fn is_generic_album_placeholder(value: &str) -> bool {
    if value.trim().is_empty() {
        return true;
    }
    matches!(
        normalize_for_match(value).as_str(),
        "unknown" | "unknown album" | "album inconnu"
    )
}

fn is_soundtrack_album(album: &str) -> bool {
    let lower = album.to_lowercase();
    lower.contains("original motion picture soundtrack")
        || lower.contains("original soundtrack")
        || lower.contains("(ost)")
        || lower.contains("[ost]")
}

/// Détecte un titre d'album rétrospectif d'un seul artiste (`Best of`, `Greatest Hits`, etc.).
/// Ces albums conservent l'artiste principal comme `TPE2` (jamais `Various Artists`),
/// mais reçoivent une légère pénalité en scoring API face à l'album studio original.
pub fn looks_like_artist_retrospective_album(album: &str) -> bool {
    let norm = normalize_for_match(album);
    if norm.is_empty() {
        return false;
    }
    const RETROSPECTIVE_MARKERS: &[&str] = &[
        "best of",
        "greatest hits",
        "very best of",
        "ultimate collection",
        "essential collection",
        "the essential",
        "the collection",
        "the singles",
        "singles collection",
        "platinum collection",
        "hits collection",
        "complete collection",
        "anthology",
    ];
    RETROSPECTIVE_MARKERS.iter().any(|m| norm.contains(m))
}

/// Détecte un titre d'album typique de compilation multi-artistes (`NOW That's What I Call...`,
/// `NRJ Hits`, `Grammy Nominees`, `Pop Party`, bandes originales multi-artistes, etc.),
/// en excluant les albums qui portent le nom de l'artiste principal.
pub fn looks_like_multi_artist_compilation_album(album: &str, primary_artist: &str) -> bool {
    let alb_norm = normalize_for_match(album);
    if alb_norm.is_empty() {
        return false;
    }
    let primary_norm = normalize_for_match(primary_artist);
    if !primary_norm.is_empty() && primary_norm.len() >= 3 && alb_norm.contains(&primary_norm) {
        return false;
    }

    if is_soundtrack_album(album) {
        return true;
    }

    const MULTI_ARTIST_MARKERS: &[&str] = &[
        "various artists",
        "now that s what i call",
        "now thats what i call",
        "nrj hits",
        "nrj music",
        "bravo hits",
        "ministry of sound",
        "grammy nominees",
        "hit connection",
        "pop party",
        "party hits",
        "summer hits",
        "winter hits",
        "club hits",
        "dance hits",
        "mega hits",
        "top hits",
        "100 hits",
        "hits 19",
        "hits 20",
        "compilation",
    ];
    MULTI_ARTIST_MARKERS.iter().any(|m| alb_norm.contains(m))
}

/// Ajustement de score API selon le type de sortie :
/// - Forte pénalité (`-0.28`) pour les compilations multi-artistes (`Various Artists`, etc.)
///   afin qu'un album studio, EP ou single de l'artiste principal l'emporte toujours.
/// - Légère pénalité (`-0.06`) pour les `Best of` / `Greatest Hits` d'artiste unique.
/// - Léger bonus (`+0.03`) pour un album studio / EP / single de l'artiste.
pub fn album_release_score_adjustment(
    collection_artist: Option<&str>,
    album: Option<&str>,
    primary_artist: &str,
    is_compilation: bool,
) -> f32 {
    let col_is_va = collection_artist.is_some_and(is_compilation_artist_value);
    let album_is_va_comp =
        album.is_some_and(|a| looks_like_multi_artist_compilation_album(a, primary_artist));

    if is_compilation || col_is_va || album_is_va_comp {
        return -0.28;
    }

    if album.is_some_and(looks_like_artist_retrospective_album) {
        return -0.06;
    }

    0.03
}

fn detect_compilation_fields(
    is_compilation_flag: bool,
    collection_artist: Option<&str>,
    album: Option<&str>,
    primary_artist: &str,
) -> bool {
    if let Some(col_artist) = collection_artist.map(str::trim).filter(|s| !s.is_empty()) {
        if is_compilation_artist_value(col_artist) {
            return true;
        }
        // Un album attribué à un artiste principal ou duo nommé (ex. "Lady Gaga",
        // "Tony Bennett", "Tony Bennett & Lady Gaga") ne doit jamais être forcé en
        // "Various Artists" / TCMP=1 à cause d'un flag parasite ou d'un titre "Best of".
        if !is_generic_artist_placeholder(col_artist) {
            return false;
        }
    }

    let primary_norm = normalize_for_match(primary_artist);
    let album_mentions_primary = album.is_some_and(|alb| {
        let alb_norm = normalize_for_match(alb);
        !primary_norm.is_empty() && primary_norm.len() >= 3 && alb_norm.contains(&primary_norm)
    });

    if is_compilation_flag {
        if let Some(alb) = album
            && (album_mentions_primary || looks_like_artist_retrospective_album(alb))
        {
            return false;
        }
        return true;
    }

    if let Some(alb) = album
        && is_soundtrack_album(alb)
        && !album_mentions_primary
    {
        return true;
    }

    false
}

/// Normalise le champ `TALB` (Album) selon les règles strictes Phase 1 :
/// - Album studio : `Nom de l'Album` (sans suffixe).
/// - EP : suffixe unique ` - EP` (sans doublon ` - EP - EP`).
/// - Single : suffixe unique ` - Single` (sans doublon).
/// - Album vide ou placeholder générique : `<Titre nettoyé> - Single`.
pub fn normalize_album_name(
    raw_album: Option<&str>,
    fallback_title: &str,
    track_total: Option<u32>,
) -> String {
    let cleaned_fallback = {
        let stripped_ep = ep_suffix_re().replace(fallback_title, "");
        let stripped = single_suffix_re().replace(&stripped_ep, "");
        let c = collapse_spaces(&stripped);
        if c.is_empty() {
            "Untitled".to_string()
        } else {
            c
        }
    };

    let raw = raw_album.map(collapse_spaces).unwrap_or_default();
    if is_generic_album_placeholder(&raw) {
        return format!("{cleaned_fallback} - Single");
    }

    if ep_suffix_re().is_match(&raw) {
        let base = collapse_spaces(&ep_suffix_re().replace(&raw, ""));
        if base.is_empty() {
            return format!("{cleaned_fallback} - EP");
        }
        return format!("{base} - EP");
    }

    if single_suffix_re().is_match(&raw) {
        let base = collapse_spaces(&single_suffix_re().replace(&raw, ""));
        if base.is_empty() {
            return format!("{cleaned_fallback} - Single");
        }
        return format!("{base} - Single");
    }

    if track_total == Some(1)
        && normalize_for_match(&raw) == normalize_for_match(&cleaned_fallback)
    {
        return format!("{raw} - Single");
    }

    raw
}

/// Applique de manière idempotente les règles strictes de nomenclature Phase 1 sur un `TrackMetadata`
/// déjà construit (ex. validation manuelle, cache UI, export direct).
pub fn enforce_nomenclature_rules(metadata: &TrackMetadata) -> TrackMetadata {
    let mut normalized = normalize_track_metadata(RawMetadataInput {
        title: metadata.title.clone(),
        artist: metadata.artist.clone(),
        collection_artist: (!metadata.album_artist.trim().is_empty())
            .then(|| metadata.album_artist.clone()),
        album: (!metadata.album.trim().is_empty()).then(|| metadata.album.clone()),
        track_number: metadata.track_number,
        track_total: metadata.track_total,
        disc_number: metadata.disc_number,
        disc_total: metadata.disc_total,
        year: metadata.year,
        genre: metadata.genre.clone(),
        artwork_url: metadata.artwork_url.clone(),
        is_compilation: metadata.is_compilation,
        source: metadata.source.clone().unwrap_or(MetadataSource::Manual),
    });
    normalized.source = metadata.source.clone();
    normalized.lyrics = metadata.lyrics.clone();
    normalized.synced_lyrics = metadata.synced_lyrics.clone();
    normalized.bpm = metadata.bpm;
    normalized.initial_key = metadata.initial_key.clone();
    normalized
}

/// Applique intégralement les règles strictes de tagging Phase 1 (§4.3) sur une piste brute.
pub fn normalize_track_metadata(raw: RawMetadataInput) -> TrackMetadata {
    // 1. Extraire les featurings éventuellement présents dans Artist (`TPE1`)
    let (artist_cleaned, mut feat_chunks) = split_artist_feat(&raw.artist);
    let artist = if artist_cleaned.is_empty() {
        "Unknown Artist".to_string()
    } else {
        artist_cleaned
    };

    // 2. Extraire les featurings éventuellement présents dans Title (`TIT2`)
    let (base_title_raw, title_feats) = extract_title_feats(&raw.title);
    feat_chunks.extend(title_feats);

    let (title_core, trailing_versions) = split_trailing_version_tags(&base_title_raw);
    let normalized_feats = normalize_and_dedup_feat_list(&feat_chunks, &artist);

    let final_title = match normalized_feats {
        Some(feats) => {
            if trailing_versions.is_empty() {
                format!("{title_core} (feat. {feats})")
            } else {
                format!(
                    "{title_core} (feat. {feats}) {}",
                    trailing_versions.join(" ")
                )
            }
        }
        None => base_title_raw.clone(),
    };

    // 3. Compilation / BO vs Album Artist (`TPE2`) toujours renseigné
    let primary_artist = extract_primary_artist(&artist);
    let is_compilation = detect_compilation_fields(
        raw.is_compilation,
        raw.collection_artist.as_deref(),
        raw.album.as_deref(),
        &primary_artist,
    );
    let album_artist = if is_compilation {
        "Various Artists".to_string()
    } else if let Some(col_artist) = raw.collection_artist.as_deref().map(collapse_spaces)
        && !col_artist.is_empty()
        && !is_generic_artist_placeholder(&col_artist)
    {
        let primary = extract_primary_artist(&col_artist);
        if primary.is_empty() {
            primary_artist
        } else {
            primary
        }
    } else {
        primary_artist
    };

    // 4. Séparation stricte Albums / EPs / Singles dans `TALB` (jamais d'album vide)
    let album_fallback_title = if base_title_raw.is_empty() {
        final_title.as_str()
    } else {
        base_title_raw.as_str()
    };
    let album = normalize_album_name(raw.album.as_deref(), album_fallback_title, raw.track_total);

    // 5. Multi-disques : s'assurer que disc_number est rempli si disc_total > 1
    let (disc_number, disc_total) = match (raw.disc_number, raw.disc_total) {
        (Some(dn), Some(dt)) if dt > 1 => (Some(dn), Some(dt)),
        (None, Some(dt)) if dt > 1 => (Some(1), Some(dt)),
        (Some(dn), dt) => (Some(dn), dt),
        (None, dt) => (None, dt),
    };

    let genre = raw
        .genre
        .and_then(|g| crate::identification::normalizer::clean_genre(Some(&g)));

    TrackMetadata {
        title: crate::identification::normalizer::to_nfc(&final_title),
        artist: crate::identification::normalizer::to_nfc(&artist),
        album_artist: crate::identification::normalizer::to_nfc(&album_artist),
        album: crate::identification::normalizer::to_nfc(&album),
        track_number: raw.track_number,
        track_total: raw.track_total,
        disc_number,
        disc_total,
        year: raw.year,
        genre,
        artwork_url: raw.artwork_url,
        is_compilation,
        source: Some(raw.source),
        lyrics: None,
        synced_lyrics: None,
        bpm: None,
        initial_key: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_protected_keywords_without_false_positives() {
        assert_eq!(
            detect_protected_keyword("01 - The Sims Theme (Junkie XL Remix).mp3"),
            Some("remix")
        );
        assert_eq!(
            detect_protected_keyword("Daft Punk - Alive (Live at Coachella).flac"),
            Some("live")
        );
        assert_eq!(
            detect_protected_keyword("SZA - Kill Bill (Sped Up).mp3"),
            Some("sped up")
        );
        assert_eq!(
            detect_protected_keyword("CLM-RST - still love you (Slowed).mp3"),
            Some("slowed")
        );
        assert_eq!(
            detect_protected_keyword("Magdalena Bay - Killshot (Slowed + Reverb).mp3"),
            Some("slowed")
        );
        assert_eq!(
            detect_protected_keyword("Be Like A Woman (Slowed Down Version).mp3"),
            Some("slowed")
        );
        assert_eq!(
            detect_protected_keyword("Song (Nightcore).mp3"),
            Some("nightcore")
        );
        // Faux positifs à éviter
        assert_eq!(detect_protected_keyword("Olivia Rodrigo - Drivers License.mp3"), None);
        assert_eq!(detect_protected_keyword("Adele - Deliverance.mp3"), None);
        assert_eq!(detect_protected_keyword("Niall Horan - Slow Hands.mp3"), None);
    }

    #[test]
    fn detects_all_extended_protected_variant_markers_issue_88() {
        let cases = [
            ("Lady Gaga - Free Woman (Demo).mp3", "demo"),
            ("Lady Gaga - Angel Down [Work Tape].flac", "work tape"),
            ("Lady Gaga - Angel Down (Worktape).flac", "worktape"),
            ("Nintendo - Pause Menu (Alternate Mix).mp3", "alternate"),
            ("Artist - Track [Alt].mp3", "alt"),
            ("Artist - Song (Acoustic).mp3", "acoustic"),
            ("Artist - Song [Piano].wav", "piano"),
            ("Artist - Song (Acapella).mp3", "acapella"),
            ("Artist - Song (Instrumental).mp3", "instrumental"),
            ("Artist - Song (Club Edit).mp3", "edit"),
            ("Artist - Song (Extended Version).mp3", "version"),
            ("Artist - Song (Club Mix).mp3", "mix"),
            ("Artist - Song [VIP].mp3", "vip"),
            ("Artist - Song (Unreleased).mp3", "unreleased"),
            ("_! Unreleased - Kim Petras - Deeper.mp3", "unreleased"),
            ("Artist - Song - Demo.mp3", "demo"),
            ("Artist - Song (Live).mp3", "live"),
            ("Artist - Song (Remix).mp3", "remix"),
            ("Artist - Song (Slowed).mp3", "slowed"),
            ("Artist - Song (Sped Up).mp3", "sped up"),
        ];

        for (input, expected) in cases {
            assert_eq!(
                detect_protected_keyword(input),
                Some(expected),
                "Failed to detect protected marker for: {input}"
            );
        }

        // Vérifie la canonisation des alias (Worktape == Work Tape, Alt == Alternate)
        assert_eq!(
            detect_all_protected_keywords("Angel Down [Worktape]"),
            vec!["work tape"]
        );
        assert_eq!(
            detect_all_protected_keywords("Pause Menu (Alt Mix)"),
            vec!["alternate", "mix"]
        );
    }

    #[test]
    fn avoids_false_positives_on_ambiguous_studio_titles_while_matching_explicit_variants() {
        // Titres studio normaux : NE DOIVENT PAS déclencher Version protégée
        let studio_titles = [
            "Madonna - Live to Tell.mp3",
            "Billy Joel - Piano Man.mp3",
            "T.I. - Live Your Life (feat. Rihanna).mp3",
            "Alt-J - Breezeblocks.mp3",
            "Melanie C - Version of Me.mp3",
            "Artist - Mix It Up.mp3",
            "Modest Mouse - Edit the Sad Parts.mp3",
        ];
        for title in studio_titles {
            assert_eq!(
                detect_protected_keyword(title),
                None,
                "Studio title must NOT trigger protected version: {title}"
            );
        }

        // Formes explicites, entre parenthèses/crochets ou en suffixe `-` / `~` : DOIVENT déclencher
        let explicit_variants = [
            ("Madonna - Live to Tell (Live).mp3", "live"),
            ("Artist - Track Live from Paris.mp3", "live"),
            ("Artist - Track - Live.mp3", "live"),
            ("Artist - Track ~ Live.mp3", "live"),
            ("Lady Gaga - Million Reasons Piano Demo.mp3", "demo"),
            ("Artist - Song Piano Version.mp3", "piano"),
            ("Artist - Song - Piano.mp3", "piano"),
            ("Artist - Song Radio Edit.mp3", "edit"),
            ("Artist - Song Alternate Mix.mp3", "alternate"),
            ("Artist - Song Club Mix.mp3", "mix"),
            ("Artist - Song - Alt.mp3", "alt"),
            ("Artist - Song Alt Version.mp3", "version"),
            ("Artist - Song Extended Version.mp3", "version"),
        ];
        for (input, expected) in explicit_variants {
            assert_eq!(
                detect_protected_keyword(input),
                Some(expected),
                "Explicit variant must trigger protected version: {input}"
            );
        }
    }

    #[test]
    fn cleans_unreleased_and_exclus_prefixes_before_splitting_artist_title() {
        let parsed = build_search_query(
            Path::new("/Users/jujutravail/Music/_! Unreleased - Kim-Petras - Deeper.mp3"),
            &ExistingTrackTags::default(),
        );
        assert_eq!(parsed.artist_hint.as_deref(), Some("Kim-Petras"));
        assert_eq!(parsed.title_hint, "Deeper");
        assert_eq!(parsed.search_term, "Kim-Petras Deeper");

        assert_eq!(
            clean_filename_stem("[EXCLUS] La Fève - FINIS-LES REMIX [Prod. @B.June].mp3"),
            "La Fève - FINIS-LES REMIX"
        );
    }

    #[test]
    fn formats_featuring_and_locks_single_album_artist() {
        let meta = normalize_track_metadata(RawMetadataInput {
            title: "Chulo pt.2 [ft. Tokischa, Young Miko]".to_string(),
            artist: "Bad Gyal".to_string(),
            collection_artist: Some("Bad Gyal & Tokischa".to_string()),
            album: Some("La Joia".to_string()),
            track_number: Some(4),
            track_total: Some(15),
            disc_number: Some(1),
            disc_total: Some(1),
            year: Some(2024),
            genre: Some("Urbano latino".to_string()),
            artwork_url: None,
            is_compilation: false,
            source: MetadataSource::AppleMusic,
        });

        assert_eq!(meta.title, "Chulo pt.2 (feat. Tokischa & Young Miko)");
        assert_eq!(meta.artist, "Bad Gyal");
        assert_eq!(meta.album_artist, "Bad Gyal");
        assert_eq!(meta.album, "La Joia");

        // Ne jamais interpréter la fin d'un mot en "-ft" (Daft, Left, Soft) comme "ft."
        let daft = normalize_track_metadata(RawMetadataInput {
            title: "Get Lucky (Daft Punk Remix)".to_string(),
            artist: "Daft Punk".to_string(),
            collection_artist: None,
            album: None,
            track_number: None,
            track_total: None,
            disc_number: None,
            disc_total: None,
            year: Some(2013),
            genre: None,
            artwork_url: None,
            is_compilation: false,
            source: MetadataSource::YtDlp,
        });
        assert_eq!(daft.title, "Get Lucky (Daft Punk Remix)");
        assert_eq!(strip_feat_from_title("Left & Right"), "Left & Right");
        assert_eq!(strip_feat_from_title("Soft Touch"), "Soft Touch");
    }

    #[test]
    fn handles_single_and_compilation_and_multidisc_rules() {
        let single = normalize_track_metadata(RawMetadataInput {
            title: "Bling-Bang-Bang-Born".to_string(),
            artist: "Creepy Nuts".to_string(),
            collection_artist: None,
            album: Some("Bling-Bang-Bang-Born - Single".to_string()),
            track_number: Some(1),
            track_total: Some(1),
            disc_number: None,
            disc_total: None,
            year: Some(2024),
            genre: Some("Hip-Hop/Rap".to_string()),
            artwork_url: None,
            is_compilation: false,
            source: MetadataSource::AppleMusic,
        });
        assert_eq!(single.album, "Bling-Bang-Bang-Born - Single");

        let ost = normalize_track_metadata(RawMetadataInput {
            title: "Sunflower".to_string(),
            artist: "Post Malone & Swae Lee".to_string(),
            collection_artist: Some("Various Artists".to_string()),
            album: Some("Spider-Man: Into the Spider-Verse (Original Motion Picture Soundtrack)".to_string()),
            track_number: Some(2),
            track_total: Some(13),
            disc_number: Some(2),
            disc_total: Some(2),
            year: Some(2018),
            genre: Some("Soundtrack".to_string()),
            artwork_url: None,
            is_compilation: false,
            source: MetadataSource::AppleMusic,
        });
        assert!(ost.is_compilation);
        assert_eq!(ost.album_artist, "Various Artists");
        assert_eq!(ost.artist, "Post Malone & Swae Lee");
        assert_eq!(ost.disc_number, Some(2));
        assert_eq!(ost.disc_total, Some(2));
    }

    #[test]
    fn builds_clean_search_query_from_noisy_filename() {
        let parsed = build_search_query(
            Path::new("01 - Mariah Carey - Reflections (Official Audio) [320kbps].mp3"),
            &ExistingTrackTags::default(),
        );
        assert_eq!(parsed.artist_hint.as_deref(), Some("Mariah Carey"));
        assert_eq!(parsed.title_hint, "Reflections");
        assert_eq!(parsed.search_term, "Mariah Carey Reflections");
    }

    #[test]
    fn strips_track_number_prefixes_while_preserving_protected_keywords_and_years() {
        for sample in [
            "05 T mimi.mp3",
            "05 - T mimi.mp3",
            "05. T mimi.mp3",
            "1-05 T mimi.mp3",
            "(05) T mimi.mp3",
            "[05] - T mimi (Official Audio) [HD].mp3",
        ] {
            assert_eq!(clean_filename_stem(sample), "T mimi", "failed on {sample}");
        }

        assert_eq!(clean_filename_stem("1999 - Prince.mp3"), "1999 - Prince");
        assert_eq!(clean_filename_stem("24K Magic.mp3"), "24K Magic");
        assert_eq!(clean_filename_stem("05 T mimi (Remix).mp3"), "T mimi (Remix)");
        assert_eq!(clean_filename_stem("05 Song (Sped Up).mp3"), "Song (Sped Up)");
        assert_eq!(clean_filename_stem("01 Track (Live).flac"), "Track (Live)");
    }

    #[test]
    fn enriches_query_with_existing_artist_and_album_artist_tags() {
        let with_artist_only = build_search_query(
            Path::new("/Users/jujutravail/Downloads/05 T mimi.mp3"),
            &ExistingTrackTags {
                artist: Some("Shay".to_string()),
                ..Default::default()
            },
        );
        assert_eq!(with_artist_only.artist_hint.as_deref(), Some("Shay"));
        assert_eq!(with_artist_only.title_hint, "T mimi");
        assert_eq!(with_artist_only.search_term, "Shay T mimi");

        let with_album_artist_only = build_search_query(
            Path::new("/Users/jujutravail/Downloads/05 T mimi.mp3"),
            &ExistingTrackTags {
                album_artist: Some("Shay".to_string()),
                album: Some("Pourvu qu'il pleuve".to_string()),
                ..Default::default()
            },
        );
        assert_eq!(with_album_artist_only.artist_hint.as_deref(), Some("Shay"));
        assert_eq!(
            with_album_artist_only.album_hint.as_deref(),
            Some("Pourvu qu'il pleuve")
        );
        assert_eq!(with_album_artist_only.title_hint, "T mimi");
        assert_eq!(with_album_artist_only.search_term, "Shay T mimi");
    }

    #[test]
    fn enriches_query_from_parent_folders_and_ignores_generic_folders() {
        let from_folders = build_search_query(
            Path::new("/Users/jujutravail/Music/Shay/Pourvu qu'il pleuve/05 T mimi.mp3"),
            &ExistingTrackTags::default(),
        );
        assert_eq!(from_folders.artist_hint.as_deref(), Some("Shay"));
        assert_eq!(
            from_folders.album_hint.as_deref(),
            Some("Pourvu qu'il pleuve")
        );
        assert_eq!(from_folders.title_hint, "T mimi");
        assert_eq!(from_folders.search_term, "Shay T mimi");

        for generic in [
            "/Users/jujutravail/Downloads/05 T mimi.mp3",
            "/Users/jujutravail/Téléchargements/05 T mimi.mp3",
            "/Users/jujutravail/Desktop/05 T mimi.mp3",
            "/Users/jujutravail/Bureau/05 T mimi.mp3",
        ] {
            let parsed = build_search_query(Path::new(generic), &ExistingTrackTags::default());
            assert_eq!(parsed.artist_hint, None, "generic folder leaked on {generic}");
            assert_eq!(parsed.title_hint, "T mimi");
            assert_eq!(parsed.search_term, "T mimi");
        }
    }

    #[test]
    fn never_injects_bulk_folder_names_into_search_query_but_keeps_real_artist_folders() {
        let tags = ExistingTrackTags::default();

        let all_music =
            build_search_query(Path::new("/Volumes/Archive/all music/008 - Pause Menu.mp3"), &tags);
        assert_eq!(all_music.artist_hint, None);
        assert_eq!(all_music.album_hint, None);
        assert!(
            !normalize_for_match(&all_music.search_term).contains("all music"),
            "folder leaked in query: {}",
            all_music.search_term
        );
        assert_eq!(all_music.title_hint, "Pause Menu");
        assert_eq!(all_music.search_term, "Pause Menu");

        let mediahuman = build_search_query(
            Path::new("MediaHuman_Download_juju/01 - Unity.mp3"),
            &tags,
        );
        assert_eq!(mediahuman.artist_hint, None);
        assert!(
            !normalize_for_match(&mediahuman.search_term).contains("mediahuman"),
            "folder leaked in query: {}",
            mediahuman.search_term
        );
        assert_eq!(mediahuman.search_term, "Unity");

        for bulk in [
            "/x/Vrac/01 - Song.mp3",
            "/x/Various Artists/01 - Song.mp3",
            "/x/Unknown Album/01 - Song.mp3",
            "/x/Compilations/01 - Song.mp3",
            "/x/Nouveau dossier/01 - Song.mp3",
        ] {
            let parsed = build_search_query(Path::new(bulk), &tags);
            assert_eq!(parsed.artist_hint, None, "bulk folder leaked on {bulk}");
            assert_eq!(parsed.search_term, "Song");
        }

        let real_artist = build_search_query(
            Path::new("/Users/jujutravail/Music/Lady Gaga/01 - Disease.mp3"),
            &tags,
        );
        assert_eq!(real_artist.artist_hint.as_deref(), Some("Lady Gaga"));
        assert_eq!(real_artist.title_hint, "Disease");
        assert_eq!(real_artist.search_term, "Lady Gaga Disease");
    }

    #[test]
    fn normalizes_accents_apostrophes_and_genres() {
        assert_eq!(normalize_for_match("Más Cara"), normalize_for_match("Mas Cara"));
        assert_eq!(normalize_for_match("T’mimi"), "t mimi");
        assert_eq!(normalize_for_match("T'mimi"), "t mimi");
        assert_eq!(normalize_for_match("T   mimi"), "t mimi");

        assert_eq!(normalize_genre_to_english("Hip-hop/Rap"), "Hip-Hop/Rap");
        assert_eq!(normalize_genre_to_english("Variété française"), "French Pop");
        assert_eq!(normalize_genre_to_english("Électronique"), "Electronic");
        assert_eq!(normalize_genre_to_english("Musique latine"), "Latin");
        assert_eq!(normalize_genre_to_english("R&B / Soul"), "R&B/Soul");
        assert_eq!(normalize_genre_to_english("Afro\u{00a0}pop"), "Afro-Pop");
        assert_eq!(normalize_genre_to_english("Urbano latino"), "Urbano latino");
    }

    #[test]
    fn strips_duplicate_copy_suffixes_while_preserving_musical_numbers() {
        let nuevayol = build_search_query(
            Path::new("/Users/jujutravail/Downloads/Bad Bunny - NUEVAYoL__2.mp3"),
            &ExistingTrackTags::default(),
        );
        assert_eq!(nuevayol.artist_hint.as_deref(), Some("Bad Bunny"));
        assert_eq!(nuevayol.title_hint, "NUEVAYoL");
        assert_eq!(nuevayol.search_term, "Bad Bunny NUEVAYoL");

        for sample in [
            "Bad Bunny - NUEVAYoL__3.mp3",
            "Bad Bunny - NUEVAYoL_1.mp3",
            "Bad Bunny - NUEVAYoL_2.mp3",
            "Bad Bunny - NUEVAYoL (1).mp3",
            "Bad Bunny - NUEVAYoL (2).mp3",
            "Bad Bunny - NUEVAYoL - Copy.mp3",
            "Bad Bunny - NUEVAYoL copie.mp3",
            "Bad Bunny - NUEVAYoL__2 (Official Audio).mp3",
        ] {
            assert_eq!(
                clean_filename_stem(sample),
                "Bad Bunny - NUEVAYoL",
                "failed on {sample}"
            );
        }

        assert_eq!(clean_filename_stem("Bad Gyal - Chulo pt.2.mp3"), "Bad Gyal - Chulo pt.2");
        assert_eq!(clean_filename_stem("Bad Gyal - Chulo pt. 2.mp3"), "Bad Gyal - Chulo pt. 2");
        assert_eq!(clean_filename_stem("Artist - Song Part 2.mp3"), "Artist - Song Part 2");
        assert_eq!(clean_filename_stem("Artist - Mix Vol. 2.mp3"), "Artist - Mix Vol. 2");
        assert_eq!(clean_filename_stem("Artist - Track v2.mp3"), "Artist - Track v2");
        assert_eq!(
            clean_filename_stem("Artist - Track (Remix 2).mp3"),
            "Artist - Track (Remix 2)"
        );
        assert_eq!(
            clean_filename_stem("Bad_Gyal_-_Chulo_pt_2.mp3"),
            "Bad Gyal - Chulo pt 2"
        );
    }

    #[test]
    fn recognizes_tagcrate_export_folders_in_lowercase() {
        assert!(is_generic_folder_name(&normalize_for_match("TagCrate")));
        assert!(is_generic_folder_name(&normalize_for_match(
            "TagCrate_Export"
        )));
        assert!(is_generic_folder_name(&normalize_for_match(
            "Tagmaster DJ"
        )));
        assert!(is_generic_folder_name(&normalize_for_match(
            "Tagmaster_DJ_Export"
        )));
        assert!(!is_generic_folder_name(&normalize_for_match("Daft Punk")));
    }

    #[test]
    fn phase1_moves_feat_from_artist_to_title_and_cleans_tpe1() {
        let meta = normalize_track_metadata(RawMetadataInput {
            title: "Unholy".to_string(),
            artist: "Kim Petras ft. Azealia Banks".to_string(),
            collection_artist: None,
            album: Some("Feed the Beast".to_string()),
            track_number: Some(1),
            track_total: Some(15),
            disc_number: Some(1),
            disc_total: Some(1),
            year: Some(2023),
            genre: Some("Pop".to_string()),
            artwork_url: None,
            is_compilation: false,
            source: MetadataSource::Manual,
        });
        assert_eq!(meta.artist, "Kim Petras");
        assert_eq!(meta.album_artist, "Kim Petras");
        assert_eq!(meta.title, "Unholy (feat. Azealia Banks)");
        assert_eq!(meta.album, "Feed the Beast");

        // Variantes: featuring, with, [feat. ...], (ft ...)
        let with_variant = normalize_track_metadata(RawMetadataInput {
            title: "Die With A Smile (with Bruno Mars)".to_string(),
            artist: "Lady Gaga".to_string(),
            collection_artist: None,
            album: None,
            track_number: None,
            track_total: None,
            disc_number: None,
            disc_total: None,
            year: Some(2024),
            genre: None,
            artwork_url: None,
            is_compilation: false,
            source: MetadataSource::AppleMusic,
        });
        assert_eq!(with_variant.artist, "Lady Gaga");
        assert_eq!(with_variant.album_artist, "Lady Gaga");
        assert_eq!(with_variant.title, "Die With A Smile (feat. Bruno Mars)");
        assert_eq!(with_variant.album, "Die With A Smile - Single");

        // Un "with" nu dans un titre ne doit jamais être pris pour un featuring
        let bare_with = normalize_track_metadata(RawMetadataInput {
            title: "Dance with Somebody".to_string(),
            artist: "Whitney Houston".to_string(),
            collection_artist: None,
            album: Some("Whitney".to_string()),
            track_number: None,
            track_total: None,
            disc_number: None,
            disc_total: None,
            year: Some(1987),
            genre: None,
            artwork_url: None,
            is_compilation: false,
            source: MetadataSource::Manual,
        });
        assert_eq!(bare_with.title, "Dance with Somebody");
        assert_eq!(bare_with.artist, "Whitney Houston");

        // Variante "with" dans TPE1 + (ft ...) dans TIT2
        let artist_with = normalize_track_metadata(RawMetadataInput {
            title: "Track (ft Artist C)".to_string(),
            artist: "Artist A with Artist B".to_string(),
            collection_artist: None,
            album: Some("Studio Album".to_string()),
            track_number: None,
            track_total: None,
            disc_number: None,
            disc_total: None,
            year: None,
            genre: None,
            artwork_url: None,
            is_compilation: false,
            source: MetadataSource::Manual,
        });
        assert_eq!(artist_with.artist, "Artist A");
        assert_eq!(artist_with.album_artist, "Artist A");
        assert_eq!(artist_with.title, "Track (feat. Artist B & Artist C)");
    }

    #[test]
    fn phase1_deduplicates_feat_present_in_both_artist_and_title() {
        let dedup = normalize_track_metadata(RawMetadataInput {
            title: "Chulo pt.2 (feat. Tokischa & Young Miko)".to_string(),
            artist: "Bad Gyal ft. Tokischa, Young Miko".to_string(),
            collection_artist: None,
            album: Some("La Joia".to_string()),
            track_number: Some(4),
            track_total: Some(15),
            disc_number: None,
            disc_total: None,
            year: Some(2024),
            genre: None,
            artwork_url: None,
            is_compilation: false,
            source: MetadataSource::Manual,
        });
        assert_eq!(dedup.artist, "Bad Gyal");
        assert_eq!(dedup.album_artist, "Bad Gyal");
        assert_eq!(dedup.title, "Chulo pt.2 (feat. Tokischa & Young Miko)");
    }

    #[test]
    fn phase1_places_feat_before_version_and_remix_mentions() {
        let piano = normalize_track_metadata(RawMetadataInput {
            title: "Clarity (Piano Version)".to_string(),
            artist: "Zedd featuring Foxes".to_string(),
            collection_artist: None,
            album: Some("Clarity".to_string()),
            track_number: None,
            track_total: None,
            disc_number: None,
            disc_total: None,
            year: Some(2012),
            genre: None,
            artwork_url: None,
            is_compilation: false,
            source: MetadataSource::Manual,
        });
        assert_eq!(piano.artist, "Zedd");
        assert_eq!(piano.title, "Clarity (feat. Foxes) (Piano Version)");

        let remix = normalize_track_metadata(RawMetadataInput {
            title: "Song ft. Artist B (Club Remix)".to_string(),
            artist: "Artist A".to_string(),
            collection_artist: None,
            album: None,
            track_number: None,
            track_total: None,
            disc_number: None,
            disc_total: None,
            year: None,
            genre: None,
            artwork_url: None,
            is_compilation: false,
            source: MetadataSource::Manual,
        });
        assert_eq!(remix.artist, "Artist A");
        assert_eq!(remix.title, "Song (feat. Artist B) (Club Remix)");
        assert_eq!(remix.album, "Song (Club Remix) - Single");

        // Déjà dans le bon ordre : strictement idempotent
        let already_ordered = enforce_nomenclature_rules(&remix);
        assert_eq!(already_ordered.title, remix.title);
        assert_eq!(already_ordered.album, remix.album);
        assert_eq!(already_ordered.artist, remix.artist);
        assert_eq!(already_ordered.album_artist, remix.album_artist);
    }

    #[test]
    fn phase1_enforces_album_ep_single_and_never_empty_album_rules() {
        // Album vide -> <Titre nettoyé> - Single
        assert_eq!(
            normalize_album_name(None, "Midnight Rain", None),
            "Midnight Rain - Single"
        );
        assert_eq!(
            normalize_album_name(Some("   "), "Midnight Rain", None),
            "Midnight Rain - Single"
        );
        assert_eq!(
            normalize_album_name(Some("Unknown Album"), "Midnight Rain", None),
            "Midnight Rain - Single"
        );

        // EP déjà suffixé ou doublé -> unique " - EP"
        assert_eq!(
            normalize_album_name(Some("Summer Nights - EP"), "Track", Some(5)),
            "Summer Nights - EP"
        );
        assert_eq!(
            normalize_album_name(Some("Summer Nights - EP - EP"), "Track", Some(5)),
            "Summer Nights - EP"
        );
        assert_eq!(
            normalize_album_name(Some("Summer Nights (EP)"), "Track", Some(5)),
            "Summer Nights - EP"
        );

        // Single déjà suffixé ou doublé -> unique " - Single"
        assert_eq!(
            normalize_album_name(Some("Solo - Single - Single"), "Solo", Some(1)),
            "Solo - Single"
        );
        assert_eq!(
            normalize_album_name(Some("Solo (Single)"), "Solo", Some(1)),
            "Solo - Single"
        );
        assert_eq!(
            normalize_album_name(Some("Solo"), "Solo", Some(1)),
            "Solo - Single"
        );

        // Album studio -> aucun suffixe
        assert_eq!(
            normalize_album_name(Some("Random Access Memories"), "Get Lucky", Some(13)),
            "Random Access Memories"
        );
    }

    #[test]
    fn phase1_enforces_compilation_album_artist_and_flag() {
        let comp = normalize_track_metadata(RawMetadataInput {
            title: "Nightcall".to_string(),
            artist: "Kavinsky".to_string(),
            collection_artist: None,
            album: Some("Drive (Original Motion Picture Soundtrack)".to_string()),
            track_number: Some(1),
            track_total: Some(19),
            disc_number: None,
            disc_total: None,
            year: Some(2011),
            genre: Some("Electronic".to_string()),
            artwork_url: None,
            is_compilation: false,
            source: MetadataSource::AppleMusic,
        });
        assert!(comp.is_compilation);
        assert_eq!(comp.album_artist, "Various Artists");
        assert_eq!(comp.artist, "Kavinsky");

        let explicit_comp = normalize_track_metadata(RawMetadataInput {
            title: "Club Anthem".to_string(),
            artist: "DJ Alpha ft. Singer Beta".to_string(),
            collection_artist: None,
            album: Some("Ibiza 2026".to_string()),
            track_number: Some(3),
            track_total: Some(20),
            disc_number: None,
            disc_total: None,
            year: Some(2026),
            genre: Some("Dance".to_string()),
            artwork_url: None,
            is_compilation: true,
            source: MetadataSource::Manual,
        });
        assert!(explicit_comp.is_compilation);
        assert_eq!(explicit_comp.album_artist, "Various Artists");
        assert_eq!(explicit_comp.artist, "DJ Alpha");
        assert_eq!(explicit_comp.title, "Club Anthem (feat. Singer Beta)");
    }

    #[test]
    fn never_forces_various_artists_for_lady_gaga_or_tony_bennett_duet_or_best_of() {
        // Cas 1 : Lady Gaga — Do What U Want (Non R. Kelly Version) avec flag cpil=1 parasite
        let gaga_studio = normalize_track_metadata(RawMetadataInput {
            title: "Do What U Want (Non R. Kelly Version)".to_string(),
            artist: "Lady Gaga".to_string(),
            collection_artist: Some("Lady Gaga".to_string()),
            album: Some("ARTPOP".to_string()),
            track_number: Some(1),
            track_total: Some(15),
            disc_number: Some(1),
            disc_total: Some(1),
            year: Some(2013),
            genre: Some("Pop".to_string()),
            artwork_url: None,
            is_compilation: true, // flag parasite d'un .m4a iTunes
            source: MetadataSource::Manual,
        });
        assert!(!gaga_studio.is_compilation);
        assert_eq!(gaga_studio.album_artist, "Lady Gaga");
        assert_eq!(gaga_studio.artist, "Lady Gaga");

        // Cas 2 : Album "Best of" d'un seul artiste (avec ou sans flag cpil=1) -> jamais Various Artists
        let gaga_best_of = normalize_track_metadata(RawMetadataInput {
            title: "Do What U Want".to_string(),
            artist: "Lady Gaga".to_string(),
            collection_artist: None,
            album: Some("Best of Lady Gaga".to_string()),
            track_number: Some(4),
            track_total: Some(18),
            disc_number: None,
            disc_total: None,
            year: Some(2020),
            genre: Some("Pop".to_string()),
            artwork_url: None,
            is_compilation: true,
            source: MetadataSource::AppleMusic,
        });
        assert!(!gaga_best_of.is_compilation);
        assert_eq!(gaga_best_of.album_artist, "Lady Gaga");

        // Cas 3 : Tony Bennett — The Lady Is A Tramp (Ft. Lady Gaga) (duo / featuring)
        let bennett_duet = normalize_track_metadata(RawMetadataInput {
            title: "The Lady Is A Tramp (Ft. Lady Gaga)".to_string(),
            artist: "Tony Bennett".to_string(),
            collection_artist: Some("Tony Bennett & Lady Gaga".to_string()),
            album: Some("Duets II".to_string()),
            track_number: Some(1),
            track_total: Some(17),
            disc_number: Some(1),
            disc_total: Some(1),
            year: Some(2011),
            genre: Some("Jazz".to_string()),
            artwork_url: None,
            is_compilation: true,
            source: MetadataSource::AppleMusic,
        });
        assert!(!bennett_duet.is_compilation);
        assert_eq!(bennett_duet.artist, "Tony Bennett");
        assert_eq!(bennett_duet.album_artist, "Tony Bennett");
        assert_eq!(bennett_duet.title, "The Lady Is A Tramp (feat. Lady Gaga)");

        // Cas 4 : Best of sans collection_artist -> toujours Tony Bennett, jamais Various Artists
        let bennett_best_of = normalize_track_metadata(RawMetadataInput {
            title: "The Lady Is A Tramp (feat. Lady Gaga)".to_string(),
            artist: "Tony Bennett".to_string(),
            collection_artist: None,
            album: Some("The Best of Duets".to_string()),
            track_number: Some(1),
            track_total: Some(12),
            disc_number: None,
            disc_total: None,
            year: Some(2014),
            genre: Some("Jazz".to_string()),
            artwork_url: None,
            is_compilation: false,
            source: MetadataSource::Deezer,
        });
        assert!(!bennett_best_of.is_compilation);
        assert_eq!(bennett_best_of.album_artist, "Tony Bennett");
    }
}
