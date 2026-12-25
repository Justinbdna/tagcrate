//! Assistant IA local (LM Studio) & BYOK (`keyring`) guidé par l'index Rust TagCrate (Issue #67).
//!
//! Principes de sécurité & anti-hallucination :
//! - Aucun secret en clair : `ai_config.json` ne stocke que les paramètres non sensibles
//!   (`provider`, `baseUrl`, `model`, `maxTracksContext`). Les clés BYOK sont stockées
//!   exclusivement dans le coffre-fort natif OS (`keyring`).
//! - Le LLM ne fait aucun appel aux APIs musicales externes et ne manipule jamais de chemins
//!   de fichiers : il reçoit uniquement un extrait propre de l'index Rust (`id: 1..N`) et
//!   renvoie un JSON d'IDs vérifiés et dédoublonnés côté Rust.
//! - Retourne uniquement une prévisualisation (`AiPlaylistProposal`) sans jamais créer ni
//!   modifier de playlist sur disque sans validation humaine dans l'interface.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::Manager;

use crate::api::genius::{read_secret_from_keyring, write_secret_to_keyring};
use crate::mcp::McpIndexedTrack;

pub const AI_CONFIG_FILENAME: &str = "ai_config.json";
pub const DEFAULT_LM_STUDIO_URL: &str = "http://127.0.0.1:1234/v1";
pub const DEFAULT_OPENAI_URL: &str = "https://api.openai.com/v1";
pub const DEFAULT_OPENROUTER_URL: &str = "https://openrouter.ai/api/v1";
pub const DEFAULT_MAX_TRACKS_CONTEXT: usize = 250;
pub const MIN_TRACKS_CONTEXT: usize = 10;
pub const MAX_TRACKS_CONTEXT_CAP: usize = 1000;

const TEST_CONNECTION_TIMEOUT_SECS: u64 = 8;
const CHAT_COMPLETION_TIMEOUT_SECS: u64 = 90;
const MAX_PROMPT_CHARS: usize = 2000;

static AI_CONFIG_IO_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum AiProvider {
    #[default]
    LmStudio,
    Openai,
    Openrouter,
    CustomOpenai,
}

impl AiProvider {
    pub fn requires_api_key(self) -> bool {
        self != Self::LmStudio
    }

    pub fn default_base_url(self) -> &'static str {
        match self {
            Self::LmStudio => DEFAULT_LM_STUDIO_URL,
            Self::Openai => DEFAULT_OPENAI_URL,
            Self::Openrouter => DEFAULT_OPENROUTER_URL,
            Self::CustomOpenai => DEFAULT_LM_STUDIO_URL,
        }
    }

    pub fn keyring_account(self) -> Option<&'static str> {
        match self {
            Self::LmStudio => None,
            Self::Openai => Some("AI_OPENAI_API_KEY"),
            Self::Openrouter => Some("AI_OPENROUTER_API_KEY"),
            Self::CustomOpenai => Some("AI_CUSTOM_OPENAI_API_KEY"),
        }
    }

    pub fn display_label(self) -> &'static str {
        match self {
            Self::LmStudio => "LM Studio (Local)",
            Self::Openai => "OpenAI",
            Self::Openrouter => "OpenRouter",
            Self::CustomOpenai => "Compatible OpenAI",
        }
    }
}

fn default_base_url_string() -> String {
    DEFAULT_LM_STUDIO_URL.to_string()
}

fn default_max_tracks_context() -> usize {
    DEFAULT_MAX_TRACKS_CONTEXT
}

/// Configuration non sensible de l'Assistant IA (persistée dans `ai_config.json`).
/// Ne contient volontairement aucun champ de clé API.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AiConfig {
    #[serde(default)]
    pub provider: AiProvider,
    #[serde(default = "default_base_url_string")]
    pub base_url: String,
    #[serde(default)]
    pub model: String,
    #[serde(default = "default_max_tracks_context")]
    pub max_tracks_context: usize,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            provider: AiProvider::LmStudio,
            base_url: DEFAULT_LM_STUDIO_URL.to_string(),
            model: String::new(),
            max_tracks_context: DEFAULT_MAX_TRACKS_CONTEXT,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AiConnectionTestResult {
    pub ok: bool,
    pub latency_ms: u64,
    pub models: Vec<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AiProposedTrack {
    pub index_id: u32,
    pub file_path: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genre: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_secs: Option<u64>,
    pub format: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bpm: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artwork_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_artwork_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embedded_artwork_path: Option<String>,
}

impl From<&McpIndexedTrack> for AiProposedTrack {
    fn from(track: &McpIndexedTrack) -> Self {
        Self {
            index_id: track.id,
            file_path: track.file_path.clone(),
            title: track.title.clone(),
            artist: track.artist.clone(),
            album: track.album.clone(),
            genre: track.genre.clone(),
            year: track.year,
            duration_secs: track.duration_secs,
            format: track.format.clone(),
            bpm: track.bpm,
            initial_key: track.key.clone(),
            artwork_url: track.artwork_url.clone(),
            local_artwork_path: track.local_artwork_path.clone(),
            embedded_artwork_path: track.embedded_artwork_path.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AiPlaylistProposal {
    pub name: String,
    pub description: String,
    pub reasoning: String,
    pub tracks: Vec<AiProposedTrack>,
    pub track_ids: Vec<u32>,
    pub rejected_ids: Vec<u32>,
    pub analyzed_track_count: usize,
    pub total_library_count: usize,
    pub context_truncated: bool,
    pub model_used: String,
    pub provider: AiProvider,
}

fn http_client() -> Result<&'static Client, String> {
    static CLIENT: OnceLock<Result<Client, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            Client::builder()
                .user_agent(concat!(
                    "TagCrate/",
                    env!("CARGO_PKG_VERSION"),
                    " (Local AI Playlist Assistant)"
                ))
                .connect_timeout(Duration::from_secs(TEST_CONNECTION_TIMEOUT_SECS))
                .build()
                .map_err(|err| format!("Impossible d'initialiser le client HTTP IA : {err}"))
        })
        .as_ref()
        .map_err(|e| e.clone())
}

/// Résout le chemin de `ai_config.json` dans le dossier applicatif TagCrate.
pub fn resolve_ai_config_path(app: Option<&tauri::AppHandle>) -> PathBuf {
    if let Some(handle) = app
        && let Ok(data_dir) = handle.path().app_data_dir()
    {
        return data_dir.join(AI_CONFIG_FILENAME);
    }

    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join(AI_CONFIG_FILENAME)
}

fn normalize_base_url(raw: &str, provider: AiProvider) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    let resolved = if trimmed.is_empty() {
        provider.default_base_url()
    } else {
        trimmed
    };

    if !resolved.starts_with("http://") && !resolved.starts_with("https://") {
        return Err(
            "L'URL du serveur IA doit commencer par http:// ou https:// (ex. http://127.0.0.1:1234/v1)."
                .to_string(),
        );
    }

    Ok(resolved.to_string())
}

pub fn sanitize_ai_config(config: &AiConfig) -> Result<AiConfig, String> {
    let base_url = normalize_base_url(&config.base_url, config.provider)?;
    let model = config.model.trim().to_string();
    let max_tracks_context = if config.max_tracks_context == 0 {
        DEFAULT_MAX_TRACKS_CONTEXT
    } else {
        config
            .max_tracks_context
            .clamp(MIN_TRACKS_CONTEXT, MAX_TRACKS_CONTEXT_CAP)
    };

    Ok(AiConfig {
        provider: config.provider,
        base_url,
        model,
        max_tracks_context,
    })
}

fn write_file_atomically(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|err| {
            format!(
                "Impossible de créer le dossier {} : {err}",
                parent.display()
            )
        })?;
    }

    let tmp_path = path.with_extension("json.tmp");
    fs::write(&tmp_path, content).map_err(|err| {
        format!(
            "Impossible d'écrire le fichier temporaire {} : {err}",
            tmp_path.display()
        )
    })?;

    if fs::rename(&tmp_path, path).is_err() {
        fs::write(path, content).map_err(|err| {
            let _ = fs::remove_file(&tmp_path);
            format!(
                "Impossible d'enregistrer le fichier {} : {err}",
                path.display()
            )
        })?;
        let _ = fs::remove_file(&tmp_path);
    }

    Ok(())
}

pub fn load_ai_config_at_path(path: &Path) -> AiConfig {
    let _guard = AI_CONFIG_IO_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    if !path.is_file() {
        return AiConfig::default();
    }
    let Ok(raw) = fs::read_to_string(path) else {
        return AiConfig::default();
    };
    let Ok(parsed) = serde_json::from_str::<AiConfig>(&raw) else {
        return AiConfig::default();
    };
    sanitize_ai_config(&parsed).unwrap_or_default()
}

pub fn save_ai_config_at_path(path: &Path, config: &AiConfig) -> Result<AiConfig, String> {
    let sanitized = sanitize_ai_config(config)?;
    let serialized = serde_json::to_string_pretty(&sanitized)
        .map_err(|err| format!("Impossible de sérialiser la configuration IA : {err}"))?;

    let _guard = AI_CONFIG_IO_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    write_file_atomically(path, &serialized)?;
    Ok(sanitized)
}

pub fn has_api_key(provider: AiProvider) -> bool {
    let Some(account) = provider.keyring_account() else {
        return false;
    };
    read_secret_from_keyring(account).is_some()
}

pub fn read_api_key(provider: AiProvider) -> Option<String> {
    let account = provider.keyring_account()?;
    read_secret_from_keyring(account)
}

pub fn set_api_key(provider: AiProvider, api_key: &str) -> Result<bool, String> {
    let Some(account) = provider.keyring_account() else {
        return Err("LM Studio local ne nécessite aucune clé API.".to_string());
    };
    let cleaned: String = api_key
        .chars()
        .filter(|c| *c != '\r' && *c != '\n')
        .collect::<String>()
        .trim()
        .to_string();
    if cleaned.is_empty() {
        return Err("La clé API ne peut pas être vide.".to_string());
    }
    write_secret_to_keyring(account, &cleaned)?;
    Ok(true)
}

pub fn delete_api_key(provider: AiProvider) -> Result<bool, String> {
    let Some(account) = provider.keyring_account() else {
        return Ok(false);
    };
    write_secret_to_keyring(account, "")?;
    Ok(false)
}

fn apply_provider_headers(
    mut req: reqwest::RequestBuilder,
    provider: AiProvider,
    api_key: Option<&str>,
) -> reqwest::RequestBuilder {
    req = req.header("Accept", "application/json");
    if let Some(key) = api_key.map(str::trim).filter(|k| !k.is_empty()) {
        req = req.bearer_auth(key);
    }
    if provider == AiProvider::Openrouter {
        req = req
            .header("HTTP-Referer", "https://github.com/Justinbdna/tagcrate")
            .header("X-Title", "TagCrate");
    }
    req
}

fn format_reqwest_connection_error(
    err: &reqwest::Error,
    provider: AiProvider,
    base_url: &str,
    timeout_secs: u64,
) -> String {
    if err.is_timeout() {
        return format!("Délai d'attente dépassé ({timeout_secs} s) en contactant {base_url}.");
    }
    let is_local = provider == AiProvider::LmStudio
        || base_url.contains("127.0.0.1")
        || base_url.contains("localhost");
    if is_local && (err.is_connect() || err.to_string().to_lowercase().contains("connect")) {
        return format!(
            "LM Studio local n'est pas joignable sur {base_url}. Vérifiez que LM Studio est ouvert et que le serveur local (Local Server) est démarré."
        );
    }
    format!(
        "Impossible de joindre {} ({base_url}) : {err}",
        provider.display_label()
    )
}

fn extract_model_ids_from_json(value: &Value) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut models = Vec::new();

    let candidates = value
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| value.get("models").and_then(Value::as_array))
        .or_else(|| value.as_array());

    if let Some(list) = candidates {
        for item in list {
            let id = item
                .get("id")
                .and_then(Value::as_str)
                .or_else(|| item.get("name").and_then(Value::as_str))
                .or_else(|| item.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if let Some(id_str) = id
                && seen.insert(id_str.to_string())
            {
                models.push(id_str.to_string());
            }
        }
    }

    models
}

fn extract_http_error_detail(body: &str) -> Option<String> {
    let parsed: Value = serde_json::from_str(body).ok()?;
    parsed
        .get("error")
        .and_then(|e| {
            e.get("message")
                .and_then(Value::as_str)
                .or_else(|| e.as_str())
        })
        .or_else(|| parsed.get("message").and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            let truncated: String = s.chars().take(180).collect();
            truncated
        })
}

/// Teste la connexion vers `GET <base_url>/models` avec la clé optionnelle fournie.
pub async fn test_connection_with_key(
    config: &AiConfig,
    api_key: Option<&str>,
) -> AiConnectionTestResult {
    let sanitized = match sanitize_ai_config(config) {
        Ok(cfg) => cfg,
        Err(msg) => {
            return AiConnectionTestResult {
                ok: false,
                latency_ms: 0,
                models: Vec::new(),
                message: msg,
            };
        }
    };

    let clean_key = api_key.map(str::trim).filter(|k| !k.is_empty());
    if sanitized.provider.requires_api_key() && clean_key.is_none() {
        return AiConnectionTestResult {
            ok: false,
            latency_ms: 0,
            models: Vec::new(),
            message: format!(
                "Aucune clé API enregistrée pour {}. Enregistrez votre clé dans le coffre-fort système avant de tester.",
                sanitized.provider.display_label()
            ),
        };
    }

    let client = match http_client() {
        Ok(c) => c,
        Err(msg) => {
            return AiConnectionTestResult {
                ok: false,
                latency_ms: 0,
                models: Vec::new(),
                message: msg,
            };
        }
    };

    let url = format!("{}/models", sanitized.base_url);
    let started = Instant::now();
    let request = apply_provider_headers(
        client
            .get(&url)
            .timeout(Duration::from_secs(TEST_CONNECTION_TIMEOUT_SECS)),
        sanitized.provider,
        clean_key,
    );

    let response = match request.send().await {
        Ok(resp) => resp,
        Err(err) => {
            return AiConnectionTestResult {
                ok: false,
                latency_ms: started.elapsed().as_millis() as u64,
                models: Vec::new(),
                message: format_reqwest_connection_error(
                    &err,
                    sanitized.provider,
                    &sanitized.base_url,
                    TEST_CONNECTION_TIMEOUT_SECS,
                ),
            };
        }
    };

    let latency_ms = started.elapsed().as_millis() as u64;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();

    if !status.is_success() {
        let code = status.as_u16();
        let detail = extract_http_error_detail(&body);
        let message = match code {
            401 | 403 => {
                "Authentification refusée (HTTP 401/403). Vérifiez votre clé API enregistrée dans le coffre-fort."
                    .to_string()
            }
            404 => format!(
                "Endpoint /models introuvable (HTTP 404) sur {}. Vérifiez que l'URL se termine bien par /v1.",
                sanitized.base_url
            ),
            _ => match detail {
                Some(d) => format!("Le serveur IA a répondu HTTP {code} : {d}"),
                None => format!("Le serveur IA a répondu avec une erreur HTTP {code}."),
            },
        };
        return AiConnectionTestResult {
            ok: false,
            latency_ms,
            models: Vec::new(),
            message,
        };
    }

    let parsed: Value = match serde_json::from_str(&body) {
        Ok(v) => v,
        Err(_) => {
            return AiConnectionTestResult {
                ok: false,
                latency_ms,
                models: Vec::new(),
                message: "Réponse /models invalide (JSON attendu). Vérifiez l'URL du serveur OpenAI-compatible."
                    .to_string(),
            };
        }
    };

    let models = extract_model_ids_from_json(&parsed);
    let count = models.len();
    let message = if count == 0 {
        if sanitized.provider == AiProvider::LmStudio {
            "Connecté à LM Studio, mais aucun modèle n'est actuellement chargé.".to_string()
        } else {
            format!(
                "Connecté à {} ({latency_ms} ms), aucun modèle listé par /models.",
                sanitized.provider.display_label()
            )
        }
    } else if count == 1 {
        format!("Connecté · 1 modèle détecté ({latency_ms} ms)")
    } else {
        format!("Connecté · {count} modèles détectés ({latency_ms} ms)")
    };

    AiConnectionTestResult {
        ok: true,
        latency_ms,
        models,
        message,
    }
}

pub async fn test_connection(config: &AiConfig) -> AiConnectionTestResult {
    let api_key = if config.provider.requires_api_key() {
        read_api_key(config.provider)
    } else {
        None
    };
    test_connection_with_key(config, api_key.as_deref()).await
}

fn tokenize_prompt(prompt: &str) -> Vec<String> {
    prompt
        .split(|c: char| !c.is_alphanumeric())
        .map(|tok| tok.trim().to_lowercase())
        .filter(|tok| tok.chars().count() >= 3)
        .collect()
}

fn select_context_tracks(
    snapshot: &[McpIndexedTrack],
    prompt: &str,
    max_tracks: usize,
) -> (Vec<McpIndexedTrack>, bool) {
    if snapshot.len() <= max_tracks {
        let mut all = snapshot.to_vec();
        all.sort_by_key(|t| t.id);
        return (all, false);
    }

    let tokens = tokenize_prompt(prompt);
    let lower_prompt = prompt.to_lowercase();
    let wants_energetic = [
        "soirée", "soiree", "énergie", "energie", "party", "club", "dance", "sport", "workout",
        "rapide", "upbeat",
    ]
    .iter()
    .any(|kw| lower_prompt.contains(kw));
    let wants_chill = [
        "chill", "calme", "nuit", "doux", "relax", "lofi", "lo-fi", "ambient", "focus", "lent",
        "travail",
    ]
    .iter()
    .any(|kw| lower_prompt.contains(kw));

    let mut scored: Vec<(u32, u8, u32, usize)> = snapshot
        .iter()
        .enumerate()
        .map(|(idx, track)| {
            let mut score = 0u32;
            let hay_artist = track.artist.to_lowercase();
            let hay_title = track.title.to_lowercase();
            let hay_album = track.album.to_lowercase();
            let hay_genre = track.genre.as_deref().unwrap_or("").to_lowercase();
            let hay_year = track.year.map(|y| y.to_string()).unwrap_or_default();

            for tok in &tokens {
                if hay_genre.contains(tok) {
                    score += 6;
                }
                if hay_artist.contains(tok) {
                    score += 5;
                }
                if hay_title.contains(tok) {
                    score += 4;
                }
                if hay_album.contains(tok) {
                    score += 3;
                }
                if !hay_year.is_empty() && hay_year == *tok {
                    score += 4;
                }
            }

            if let Some(bpm) = track.bpm
                && ((wants_energetic && bpm >= 115) || (wants_chill && bpm <= 105))
            {
                score += 3;
            }

            let richness = u8::from(track.genre.is_some())
                + u8::from(track.bpm.is_some())
                + u8::from(track.year.is_some());

            (score, richness, track.id, idx)
        })
        .collect();

    // Tri déterministe : pertinence décroissante, richesse de tags décroissante, puis ID croissant.
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)).then_with(|| a.2.cmp(&b.2)));

    let mut selected: Vec<McpIndexedTrack> = scored
        .into_iter()
        .take(max_tracks)
        .map(|(_, _, _, idx)| snapshot[idx].clone())
        .collect();
    selected.sort_by_key(|t| t.id);

    (selected, true)
}

/// Paramètres optionnels de langue d'interface transmis par le frontend (compatible ascendante via `#[serde(default)]`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AiLanguageContext {
    #[serde(default)]
    pub ui_language: Option<String>,
}

pub(crate) fn normalize_ui_language(ui_language: Option<&str>) -> &'static str {
    match ui_language.map(str::trim) {
        Some(lang)
            if lang.eq_ignore_ascii_case("en")
                || lang.to_ascii_lowercase().starts_with("en-")
                || lang.to_ascii_lowercase().starts_with("en_") =>
        {
            "en"
        }
        _ => "fr",
    }
}

fn ui_language_display_label(ui_language: Option<&str>) -> &'static str {
    match normalize_ui_language(ui_language) {
        "en" => "English (en)",
        _ => "français (fr)",
    }
}

pub(crate) fn build_system_prompt() -> &'static str {
    concat!(
        "Tu es l'assistant de curation musicale intégré à TagCrate.\n",
        "Tu reçois une consigne utilisateur et un catalogue JSON de pistes locales identifiées par un champ numérique `id`.\n",
        "Règles strictes :\n",
        "1. Réponds UNIQUEMENT par un objet JSON valide, sans aucun texte ni balise autour, contenant les 4 clés exactes : `name`, `description`, `reasoning`, `track_ids`.\n",
        "2. Rédige `name`, `description` et `reasoning` prioritairement dans la langue de la consigne utilisateur ; si la consigne est très courte ou ambiguë, utilise la langue de l'interface indiquée (`ui_language`).\n",
        "3. Sélectionne UNIQUEMENT selon les critères demandés dans la consigne utilisateur, sans jamais inventer ni supposer un critère absent de cette consigne. Exploite les champs fournis (`artist`, `title`, `album`, `genre`, `year`, `bpm`, `key`, `hints`).\n",
        "4. Fais foi en priorité au champ `genre` et aux métadonnées du catalogue fourni : si la consigne demande un genre ou un critère précis, chaque piste retenue doit correspondre à ce critère dans ses champs fournis — préfère renvoyer 1 seule piste exacte plutôt que d'ajouter une piste d'un autre genre. N'utilise que des `id` numériques du catalogue fourni.\n",
        "5. Ne renvoie `track_ids: []` que si véritablement aucune piste du catalogue ne correspond à la demande ; explique alors brièvement pourquoi dans `reasoning`."
    )
}

pub(crate) fn build_user_prompt(
    clean_prompt: &str,
    ui_language: Option<&str>,
    analyzed_track_count: usize,
    total_library_count: usize,
    catalog_json: &str,
) -> String {
    let fallback_lang = ui_language_display_label(ui_language);
    format!(
        "CONSIGNE UTILISATEUR : \"{clean_prompt}\"\nLANGUE DE L'INTERFACE (repli si la consigne est très courte ou ambiguë) : {fallback_lang}\nRéponds prioritairement dans la langue de la consigne utilisateur ; si la consigne est très courte ou ambiguë, utilise la langue de l'interface indiquée ci-dessus (sans te laisser influencer par la langue des titres du catalogue).\n\nCatalogue disponible ({analyzed_track_count} pistes sur {total_library_count}) :\n{catalog_json}"
    )
}

fn derive_track_context_hints(track: &McpIndexedTrack) -> (bool, Vec<&'static str>) {
    if track.lyrics_excerpt.is_some() {
        return (false, Vec::new());
    }

    let title_lower = track.title.to_lowercase();
    let album_lower = track.album.to_lowercase();
    let genre_lower = track.genre.as_deref().unwrap_or("").to_lowercase();

    let explicit_instrumental = title_lower.contains("instrumental")
        || album_lower.contains("instrumental")
        || genre_lower.contains("instrumental");

    let reliable_soundtrack_score = album_lower.contains("original game soundtrack")
        || album_lower.contains("original score")
        || album_lower.contains("original motion picture soundtrack")
        || album_lower.contains("soundtrack")
        || album_lower.contains("(ost)")
        || album_lower.contains("[ost]")
        || genre_lower.contains("soundtrack")
        || genre_lower.contains("score")
        || title_lower.contains("pause menu")
        || title_lower.contains("main theme");

    let mut hints: Vec<&'static str> = Vec::new();
    if explicit_instrumental {
        hints.push("instrumental");
    }
    if reliable_soundtrack_score {
        hints.push("soundtrack");
    }

    let is_reliably_instrumental = explicit_instrumental || reliable_soundtrack_score;
    (is_reliably_instrumental, hints)
}

fn serialize_track_for_llm(track: &McpIndexedTrack) -> Value {
    let mut obj = serde_json::Map::new();
    obj.insert("id".to_string(), json!(track.id));
    obj.insert("artist".to_string(), json!(track.artist));
    obj.insert("title".to_string(), json!(track.title));
    if !track.album.is_empty() {
        obj.insert("album".to_string(), json!(track.album));
    }
    if let Some(genre) = track.genre.as_deref() {
        obj.insert("genre".to_string(), json!(genre));
    }
    if let Some(year) = track.year {
        obj.insert("year".to_string(), json!(year));
    }
    if let Some(bpm) = track.bpm {
        obj.insert("bpm".to_string(), json!(bpm));
    }
    if let Some(key) = track.key.as_deref() {
        obj.insert("key".to_string(), json!(key));
    }
    if let Some(duration_secs) = track.duration_secs {
        obj.insert("durationSecs".to_string(), json!(duration_secs));
    }
    // Ne jamais marquer `paroles: "non"` par défaut si les paroles n'ont simplement pas été téléchargées.
    if track.lyrics_excerpt.is_some() {
        obj.insert("paroles".to_string(), json!("oui"));
    }
    let (is_instrumental, hints) = derive_track_context_hints(track);
    if is_instrumental {
        obj.insert("instrumental".to_string(), json!(true));
    }
    if !hints.is_empty() {
        obj.insert("hints".to_string(), json!(hints));
    }
    Value::Object(obj)
}

#[derive(Debug, Deserialize)]
struct RawLlmProposal {
    #[serde(default)]
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    reasoning: String,
    #[serde(default, alias = "trackIds")]
    track_ids: Vec<Value>,
}

fn strip_markdown_fences(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    let start_fence = trimmed.find("```")?;
    let after_open = &trimmed[start_fence + 3..];
    let after_lang = match after_open.find('\n') {
        Some(nl) => &after_open[nl + 1..],
        None => after_open,
    };
    let end_fence = after_lang.rfind("```")?;
    Some(after_lang[..end_fence].trim())
}

fn extract_balanced_json_object(raw: &str) -> Option<&str> {
    let mut start_idx: Option<usize> = None;
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;

    for (idx, ch) in raw.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }

        match ch {
            '"' => {
                if start_idx.is_some() {
                    in_string = true;
                }
            }
            '{' => {
                if start_idx.is_none() {
                    start_idx = Some(idx);
                }
                depth += 1;
            }
            '}' => {
                if let Some(start) = start_idx {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return Some(&raw[start..=idx]);
                    }
                }
            }
            _ => {}
        }
    }

    None
}

fn strip_think_blocks(raw: &str) -> String {
    let mut current = raw.to_string();
    loop {
        let lower = current.to_ascii_lowercase();
        let Some(start) = lower.find("<think>") else {
            break;
        };
        if let Some(rel_end) = lower[start + 7..].find("</think>") {
            let end = start + 7 + rel_end + 8;
            current.replace_range(start..end, "");
        } else {
            current.truncate(start);
            break;
        }
    }
    current
}

fn parse_llm_proposal_json(raw_content: &str) -> Result<RawLlmProposal, String> {
    let stripped = strip_think_blocks(raw_content);
    let trimmed = stripped.trim();
    if trimmed.is_empty() {
        return Err("Le modèle IA a renvoyé une réponse vide.".to_string());
    }

    if let Ok(parsed) = serde_json::from_str::<RawLlmProposal>(trimmed) {
        return Ok(parsed);
    }

    if let Some(fenced) = strip_markdown_fences(trimmed) {
        if let Ok(parsed) = serde_json::from_str::<RawLlmProposal>(fenced) {
            return Ok(parsed);
        }
        if let Some(obj) = extract_balanced_json_object(fenced)
            && let Ok(parsed) = serde_json::from_str::<RawLlmProposal>(obj)
        {
            return Ok(parsed);
        }
    }

    if let Some(obj) = extract_balanced_json_object(trimmed)
        && let Ok(parsed) = serde_json::from_str::<RawLlmProposal>(obj)
    {
        return Ok(parsed);
    }

    Err(
        "La réponse du modèle IA n'est pas un JSON exploitable. Vérifiez le modèle sélectionné ou reformulez votre consigne."
            .to_string(),
    )
}

fn extract_assistant_text(response_json: &Value) -> Option<String> {
    let message = response_json
        .get("choices")
        .and_then(Value::as_array)?
        .first()?
        .get("message")?;

    let content = message.get("content")?;
    if let Some(text) = content.as_str() {
        return Some(text.to_string());
    }

    if let Some(parts) = content.as_array() {
        let joined: String = parts
            .iter()
            .filter_map(|p| p.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n");
        if !joined.trim().is_empty() {
            return Some(joined);
        }
    }

    None
}

fn parse_track_id_value(val: &Value) -> Option<u32> {
    if let Some(n) = val.as_u64() {
        return u32::try_from(n).ok();
    }
    if let Some(s) = val.as_str() {
        return s.trim().parse::<u32>().ok();
    }
    None
}

struct ProposalResolutionMeta<'a> {
    analyzed_track_count: usize,
    total_library_count: usize,
    context_truncated: bool,
    model_used: String,
    provider: AiProvider,
    ui_language: Option<&'a str>,
}

fn resolve_validated_proposal(
    raw: RawLlmProposal,
    snapshot: &[McpIndexedTrack],
    meta: ProposalResolutionMeta<'_>,
) -> Result<AiPlaylistProposal, String> {
    let lang = normalize_ui_language(meta.ui_language);
    let by_id: HashMap<u32, &McpIndexedTrack> = snapshot.iter().map(|t| (t.id, t)).collect();

    let mut seen_valid = HashSet::new();
    let mut seen_rejected = HashSet::new();
    let mut tracks = Vec::new();
    let mut track_ids = Vec::new();
    let mut rejected_ids = Vec::new();

    for raw_id in &raw.track_ids {
        let Some(id) = parse_track_id_value(raw_id) else {
            continue;
        };
        if let Some(found) = by_id.get(&id) {
            if seen_valid.insert(id) {
                track_ids.push(id);
                tracks.push(AiProposedTrack::from(*found));
            }
        } else if seen_rejected.insert(id) {
            rejected_ids.push(id);
        }
    }

    if tracks.is_empty() && !rejected_ids.is_empty() {
        return Err(format!(
            "Le modèle IA n'a renvoyé aucun ID valide de votre bibliothèque ({} identifiant(s) inexistant(s) écarté(s)). Reformulez votre demande ou changez de modèle.",
            rejected_ids.len()
        ));
    }

    let name = {
        let cleaned = raw.name.trim();
        if cleaned.is_empty() {
            if tracks.is_empty() {
                if lang == "en" {
                    "No matching tracks".to_string()
                } else {
                    "Aucune piste correspondante".to_string()
                }
            } else if lang == "en" {
                "AI-Suggested Playlist".to_string()
            } else {
                "Playlist suggérée par l'IA".to_string()
            }
        } else {
            cleaned.chars().take(80).collect()
        }
    };
    let description = raw.description.trim().chars().take(240).collect();
    let reasoning = {
        let cleaned: String = raw.reasoning.trim().chars().take(500).collect();
        if cleaned.is_empty() && tracks.is_empty() {
            if lang == "en" {
                "No tracks in your current library strictly match this request.".to_string()
            } else {
                "Aucune piste de votre bibliothèque actuelle ne correspond strictement à cette consigne."
                    .to_string()
            }
        } else {
            cleaned
        }
    };

    Ok(AiPlaylistProposal {
        name,
        description,
        reasoning,
        tracks,
        track_ids,
        rejected_ids,
        analyzed_track_count: meta.analyzed_track_count,
        total_library_count: meta.total_library_count,
        context_truncated: meta.context_truncated,
        model_used: meta.model_used,
        provider: meta.provider,
    })
}

/// Génère une proposition de playlist (prévisualisation pure, sans écriture disque)
/// à partir du snapshot d'index bibliothèque Rust.
pub(crate) async fn generate_playlist_proposal_with_key(
    config: &AiConfig,
    api_key: Option<&str>,
    prompt: &str,
    snapshot: &[McpIndexedTrack],
    ui_language: Option<&str>,
) -> Result<AiPlaylistProposal, String> {
    let clean_prompt = prompt.trim();
    if clean_prompt.is_empty() {
        return Err("Décrivez l'ambiance ou le thème souhaité avant de lancer l'IA.".to_string());
    }
    if clean_prompt.chars().count() > MAX_PROMPT_CHARS {
        return Err(format!(
            "Votre consigne est trop longue (maximum {MAX_PROMPT_CHARS} caractères)."
        ));
    }
    if snapshot.is_empty() {
        return Err(
            "Votre bibliothèque audio est vide. Importez des morceaux avant de générer une playlist IA."
                .to_string(),
        );
    }

    let sanitized = sanitize_ai_config(config)?;
    let clean_key = api_key.map(str::trim).filter(|k| !k.is_empty());
    if sanitized.provider.requires_api_key() && clean_key.is_none() {
        return Err(format!(
            "Aucune clé API enregistrée pour {}. Ajoutez votre clé dans Paramètres → Assistant IA.",
            sanitized.provider.display_label()
        ));
    }

    let model_used = if !sanitized.model.is_empty() {
        sanitized.model.clone()
    } else if sanitized.provider == AiProvider::LmStudio {
        let probe = test_connection_with_key(&sanitized, None).await;
        if !probe.ok {
            return Err(probe.message);
        }
        probe.models.into_iter().next().ok_or_else(|| {
            "Aucun modèle n'est actuellement chargé dans LM Studio. Chargez un modèle ou indiquez son identifiant dans les Paramètres."
                .to_string()
        })?
    } else {
        return Err(
            "Aucun modèle IA n'est sélectionné. Indiquez un identifiant de modèle dans Paramètres → Assistant IA."
                .to_string(),
        );
    };

    let total_library_count = snapshot.len();
    let (context_tracks, context_truncated) =
        select_context_tracks(snapshot, clean_prompt, sanitized.max_tracks_context);
    let analyzed_track_count = context_tracks.len();

    let catalog_json = serde_json::to_string(
        &context_tracks
            .iter()
            .map(serialize_track_for_llm)
            .collect::<Vec<_>>(),
    )
    .map_err(|err| format!("Impossible de préparer l'index bibliothèque pour l'IA : {err}"))?;

    let system_prompt = build_system_prompt();

    let user_prompt = build_user_prompt(
        clean_prompt,
        ui_language,
        analyzed_track_count,
        total_library_count,
        &catalog_json,
    );

    let client = http_client()?;
    let url = format!("{}/chat/completions", sanitized.base_url);
    let payload = json!({
        "model": model_used,
        "temperature": 0.15,
        "messages": [
            { "role": "system", "content": system_prompt },
            { "role": "user", "content": user_prompt }
        ]
    });

    let request = apply_provider_headers(
        client
            .post(&url)
            .timeout(Duration::from_secs(CHAT_COMPLETION_TIMEOUT_SECS))
            .json(&payload),
        sanitized.provider,
        clean_key,
    );

    let response = request.send().await.map_err(|err| {
        format_reqwest_connection_error(
            &err,
            sanitized.provider,
            &sanitized.base_url,
            CHAT_COMPLETION_TIMEOUT_SECS,
        )
    })?;

    let status = response.status();
    let body = response.text().await.unwrap_or_default();

    if !status.is_success() {
        let code = status.as_u16();
        let detail = extract_http_error_detail(&body);
        return Err(match code {
            401 | 403 => {
                "Authentification refusée (HTTP 401/403). Vérifiez votre clé API dans Paramètres → Assistant IA."
                    .to_string()
            }
            404 => format!(
                "Endpoint /chat/completions introuvable (HTTP 404) sur {}. Vérifiez l'URL ou le nom du modèle.",
                sanitized.base_url
            ),
            429 => "Limite de requêtes atteinte (HTTP 429). Réessayez dans quelques instants."
                .to_string(),
            _ => match detail {
                Some(d) => format!("Le serveur IA a retourné une erreur HTTP {code} : {d}"),
                None => format!("Le serveur IA a retourné une erreur HTTP {code}."),
            },
        });
    }

    let response_json: Value = serde_json::from_str(&body).map_err(|_| {
        "Le serveur IA a renvoyé une réponse HTTP non-JSON. Vérifiez que l'endpoint est bien compatible OpenAI."
            .to_string()
    })?;

    let assistant_text = extract_assistant_text(&response_json).ok_or_else(|| {
        "La réponse du serveur IA ne contient aucun contenu exploitable (`choices[0].message.content`)."
            .to_string()
    })?;

    let raw_proposal = parse_llm_proposal_json(&assistant_text)?;

    resolve_validated_proposal(
        raw_proposal,
        snapshot,
        ProposalResolutionMeta {
            analyzed_track_count,
            total_library_count,
            context_truncated,
            model_used,
            provider: sanitized.provider,
            ui_language,
        },
    )
}

pub(crate) async fn generate_playlist_proposal(
    config: &AiConfig,
    prompt: &str,
    snapshot: &[McpIndexedTrack],
    ui_language: Option<&str>,
) -> Result<AiPlaylistProposal, String> {
    let api_key = if config.provider.requires_api_key() {
        read_api_key(config.provider)
    } else {
        None
    };
    generate_playlist_proposal_with_key(config, api_key.as_deref(), prompt, snapshot, ui_language)
        .await
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use std::sync::Arc;

    use axum::extract::State;
    use axum::http::{HeaderMap, StatusCode};
    use axum::routing::{get, post};
    use axum::{Json, Router};
    use serde_json::{Value, json};
    use tokio::net::TcpListener;
    use tokio::sync::oneshot;

    use super::*;

    fn sample_snapshot() -> Vec<McpIndexedTrack> {
        vec![
            McpIndexedTrack {
                id: 1,
                artist: "Daft Punk".to_string(),
                album_artist: "Daft Punk".to_string(),
                title: "One More Time".to_string(),
                album: "Discovery".to_string(),
                genre: Some("House".to_string()),
                year: Some(2001),
                bpm: Some(123),
                key: Some("2A".to_string()),
                duration_secs: Some(320),
                format: "MP3".to_string(),
                file_path: "/tmp/isolated/daft-punk-one-more-time.mp3".to_string(),
                lyrics_excerpt: None,
                artwork_url: None,
                local_artwork_path: None,
                embedded_artwork_path: None,
            },
            McpIndexedTrack {
                id: 2,
                artist: "Air".to_string(),
                album_artist: "Air".to_string(),
                title: "La Femme d'Argent".to_string(),
                album: "Moon Safari".to_string(),
                genre: Some("Downtempo".to_string()),
                year: Some(1998),
                bpm: Some(92),
                key: Some("6A".to_string()),
                duration_secs: Some(430),
                format: "FLAC".to_string(),
                file_path: "/tmp/isolated/air-la-femme-dargent.flac".to_string(),
                lyrics_excerpt: None,
                artwork_url: None,
                local_artwork_path: None,
                embedded_artwork_path: None,
            },
            McpIndexedTrack {
                id: 3,
                artist: "Fred again..".to_string(),
                album_artist: "Fred again..".to_string(),
                title: "Delilah (pull me out of this)".to_string(),
                album: "Actual Life 3".to_string(),
                genre: Some("Electronic".to_string()),
                year: Some(2022),
                bpm: Some(134),
                key: Some("8A".to_string()),
                duration_secs: Some(250),
                format: "MP3".to_string(),
                file_path: "/tmp/isolated/fred-again-delilah.mp3".to_string(),
                lyrics_excerpt: None,
                artwork_url: None,
                local_artwork_path: None,
                embedded_artwork_path: None,
            },
        ]
    }

    #[derive(Clone)]
    struct MockLmState {
        models: Vec<String>,
        chat_status: StatusCode,
        chat_body: Value,
        expected_bearer: Option<String>,
        captured_chat_payload: Option<Arc<Mutex<Option<Value>>>>,
    }

    async fn mock_models_handler(
        State(state): State<Arc<MockLmState>>,
        headers: HeaderMap,
    ) -> (StatusCode, Json<Value>) {
        if let Some(expected) = &state.expected_bearer {
            let auth = headers
                .get("authorization")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            if auth != format!("Bearer {expected}") {
                return (
                    StatusCode::UNAUTHORIZED,
                    Json(json!({ "error": { "message": "Invalid API key" } })),
                );
            }
        }
        let data: Vec<Value> = state
            .models
            .iter()
            .map(|id| json!({ "id": id, "object": "model" }))
            .collect();
        (StatusCode::OK, Json(json!({ "object": "list", "data": data })))
    }

    async fn mock_chat_handler(
        State(state): State<Arc<MockLmState>>,
        headers: HeaderMap,
        Json(payload): Json<Value>,
    ) -> (StatusCode, Json<Value>) {
        if let Some(slot) = &state.captured_chat_payload
            && let Ok(mut guard) = slot.lock()
        {
            *guard = Some(payload);
        }
        if let Some(expected) = &state.expected_bearer {
            let auth = headers
                .get("authorization")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            if auth != format!("Bearer {expected}") {
                return (
                    StatusCode::UNAUTHORIZED,
                    Json(json!({ "error": { "message": "Invalid API key" } })),
                );
            }
        }
        (state.chat_status, Json(state.chat_body.clone()))
    }

    async fn spawn_mock_lm_server(state: MockLmState) -> (String, oneshot::Sender<()>) {
        let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
        let listener = TcpListener::bind(addr)
            .await
            .expect("bind loopback mock server");
        let port = listener.local_addr().expect("mock local_addr").port();

        let router = Router::new()
            .route("/v1/models", get(mock_models_handler))
            .route("/v1/chat/completions", post(mock_chat_handler))
            .with_state(Arc::new(state));

        let (tx, rx) = oneshot::channel::<()>();
        tokio::spawn(async move {
            let _ = axum::serve(listener, router)
                .with_graceful_shutdown(async move {
                    let _ = rx.await;
                })
                .await;
        });

        (format!("http://127.0.0.1:{port}/v1"), tx)
    }

    #[tokio::test]
    async fn test_connection_lists_models_and_handles_closed_port_gracefully() {
        let (base_url, shutdown) = spawn_mock_lm_server(MockLmState {
            models: vec![
                "qwen2.5-7b-instruct".to_string(),
                "llama-3.1-8b-instruct".to_string(),
            ],
            chat_status: StatusCode::OK,
            chat_body: json!({}),
            expected_bearer: None,
            captured_chat_payload: None,
        })
        .await;

        let config = AiConfig {
            provider: AiProvider::LmStudio,
            base_url: base_url.clone(),
            model: String::new(),
            max_tracks_context: 250,
        };

        let ok_result = test_connection_with_key(&config, None).await;
        assert!(ok_result.ok, "expected ok, got: {}", ok_result.message);
        assert_eq!(
            ok_result.models,
            vec![
                "qwen2.5-7b-instruct".to_string(),
                "llama-3.1-8b-instruct".to_string()
            ]
        );

        // Arrêt du mock pour obtenir un port fermé garanti
        let _ = shutdown.send(());
        tokio::time::sleep(Duration::from_millis(40)).await;

        let closed_result = test_connection_with_key(&config, None).await;
        assert!(!closed_result.ok);
        assert!(closed_result.models.is_empty());
        assert!(
            closed_result.message.contains("LM Studio"),
            "expected human LM Studio message, got: {}",
            closed_result.message
        );
    }

    #[tokio::test]
    async fn generate_proposal_parses_markdown_fenced_json_and_resolves_tracks() {
        let fenced_reply = concat!(
            "Voici votre sélection :\n",
            "```json\n",
            "{\"name\":\"French Touch Club\",\"description\":\"Sélection énergique house et électro.\",\"reasoning\":\"BPM élevé et vibe festive.\",\"track_ids\":[3, 1]}\n",
            "```\n"
        );

        let (base_url, shutdown) = spawn_mock_lm_server(MockLmState {
            models: vec!["qwen2.5-7b-instruct".to_string()],
            chat_status: StatusCode::OK,
            chat_body: json!({
                "choices": [{
                    "message": {
                        "role": "assistant",
                        "content": fenced_reply
                    }
                }]
            }),
            expected_bearer: None,
            captured_chat_payload: None,
        })
        .await;

        let config = AiConfig {
            provider: AiProvider::LmStudio,
            base_url,
            model: String::new(), // teste aussi l'auto-détection LM Studio via /v1/models
            max_tracks_context: 250,
        };

        let proposal = generate_playlist_proposal_with_key(
            &config,
            None,
            "Soirée énergie",
            &sample_snapshot(),
            Some("fr"),
        )
        .await
        .expect("proposal should succeed");

        assert_eq!(proposal.name, "French Touch Club");
        assert_eq!(proposal.description, "Sélection énergique house et électro.");
        assert_eq!(proposal.reasoning, "BPM élevé et vibe festive.");
        assert_eq!(proposal.track_ids, vec![3, 1]);
        assert!(proposal.rejected_ids.is_empty());
        assert_eq!(proposal.tracks.len(), 2);
        assert_eq!(proposal.tracks[0].title, "Delilah (pull me out of this)");
        assert_eq!(proposal.tracks[1].title, "One More Time");
        assert_eq!(proposal.model_used, "qwen2.5-7b-instruct");
        assert_eq!(proposal.analyzed_track_count, 3);
        assert_eq!(proposal.total_library_count, 3);
        assert!(!proposal.context_truncated);

        let _ = shutdown.send(());
    }

    #[tokio::test]
    async fn generate_proposal_filters_hallucinated_ids_and_deduplicates_order() {
        let (base_url, shutdown) = spawn_mock_lm_server(MockLmState {
            models: vec!["local-model".to_string()],
            chat_status: StatusCode::OK,
            chat_body: json!({
                "choices": [{
                    "message": {
                        "role": "assistant",
                        "content": "{\"name\":\"Mix Vérifié\",\"description\":\"Test anti-hallucination\",\"reasoning\":\"Ordre vérifié\",\"track_ids\":[1, 2, 999999, 2]}"
                    }
                }]
            }),
            expected_bearer: None,
            captured_chat_payload: None,
        })
        .await;

        let config = AiConfig {
            provider: AiProvider::LmStudio,
            base_url,
            model: "local-model".to_string(),
            max_tracks_context: 250,
        };

        let proposal = generate_playlist_proposal_with_key(
            &config,
            None,
            "Chill fin de nuit",
            &sample_snapshot(),
            None,
        )
        .await
        .expect("proposal should filter hallucinated IDs cleanly");

        assert_eq!(proposal.track_ids, vec![1, 2]);
        assert_eq!(proposal.rejected_ids, vec![999999]);
        assert_eq!(proposal.tracks.len(), 2);
        assert_eq!(proposal.tracks[0].index_id, 1);
        assert_eq!(proposal.tracks[1].index_id, 2);

        let _ = shutdown.send(());
    }

    #[tokio::test]
    async fn generate_proposal_handles_malformed_json_and_http_500() {
        let (bad_json_url, shutdown_bad) = spawn_mock_lm_server(MockLmState {
            models: vec!["broken-model".to_string()],
            chat_status: StatusCode::OK,
            chat_body: json!({
                "choices": [{
                    "message": {
                        "role": "assistant",
                        "content": "Désolé, voici du texte libre sans aucun JSON."
                    }
                }]
            }),
            expected_bearer: None,
            captured_chat_payload: None,
        })
        .await;

        let bad_cfg = AiConfig {
            provider: AiProvider::LmStudio,
            base_url: bad_json_url,
            model: "broken-model".to_string(),
            max_tracks_context: 250,
        };

        let err_malformed = generate_playlist_proposal_with_key(
            &bad_cfg,
            None,
            "Focus sans paroles",
            &sample_snapshot(),
            None,
        )
        .await
        .expect_err("malformed JSON must return clean error");
        assert!(err_malformed.contains("JSON"));
        let _ = shutdown_bad.send(());

        let (err500_url, shutdown_500) = spawn_mock_lm_server(MockLmState {
            models: vec!["local-model".to_string()],
            chat_status: StatusCode::INTERNAL_SERVER_ERROR,
            chat_body: json!({
                "error": { "message": "Model crashed out of VRAM" }
            }),
            expected_bearer: None,
            captured_chat_payload: None,
        })
        .await;

        let err500_cfg = AiConfig {
            provider: AiProvider::LmStudio,
            base_url: err500_url,
            model: "local-model".to_string(),
            max_tracks_context: 250,
        };

        let err_500 = generate_playlist_proposal_with_key(
            &err500_cfg,
            None,
            "Soirée énergie",
            &sample_snapshot(),
            None,
        )
        .await
        .expect_err("HTTP 500 must return clean error");
        assert!(err_500.contains("500"));
        assert!(err_500.contains("VRAM"));
        let _ = shutdown_500.send(());
    }

    #[tokio::test]
    async fn byok_provider_sends_bearer_header_and_rejects_missing_key() {
        let (base_url, shutdown) = spawn_mock_lm_server(MockLmState {
            models: vec!["gpt-4o-mini".to_string()],
            chat_status: StatusCode::OK,
            chat_body: json!({}),
            expected_bearer: Some("sk-test-secret-999".to_string()),
            captured_chat_payload: None,
        })
        .await;

        let config = AiConfig {
            provider: AiProvider::Openai,
            base_url,
            model: "gpt-4o-mini".to_string(),
            max_tracks_context: 250,
        };

        let missing = test_connection_with_key(&config, None).await;
        assert!(!missing.ok);
        assert!(missing.message.contains("Aucune clé API"));

        let wrong = test_connection_with_key(&config, Some("sk-wrong")).await;
        assert!(!wrong.ok);
        assert!(wrong.message.contains("401/403"));

        let valid = test_connection_with_key(&config, Some("sk-test-secret-999")).await;
        assert!(valid.ok);
        assert_eq!(valid.models, vec!["gpt-4o-mini".to_string()]);

        let _ = shutdown.send(());
    }

    #[test]
    fn ai_config_persistence_never_writes_api_keys_to_disk() {
        let temp_dir = std::env::temp_dir().join(format!(
            "tagcrate_ai_config_test_{}_{}",
            std::process::id(),
            crate::playlists::generate_uuid_v4()
        ));
        let config_path = temp_dir.join(AI_CONFIG_FILENAME);

        let cfg = AiConfig {
            provider: AiProvider::Openrouter,
            base_url: "https://openrouter.ai/api/v1/".to_string(),
            model: "anthropic/claude-3.5-haiku".to_string(),
            max_tracks_context: 200,
        };

        let saved = save_ai_config_at_path(&config_path, &cfg).expect("save ai config");
        assert_eq!(saved.base_url, "https://openrouter.ai/api/v1");
        assert_eq!(saved.max_tracks_context, 200);

        let raw_disk = fs::read_to_string(&config_path).expect("read saved ai_config.json");
        let lower = raw_disk.to_lowercase();
        assert!(!lower.contains("apikey"));
        assert!(!lower.contains("api_key"));
        assert!(!lower.contains("secret"));
        assert!(!lower.contains("token"));
        assert!(!lower.contains("bearer"));

        let reloaded = load_ai_config_at_path(&config_path);
        assert_eq!(reloaded, saved);

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn context_selection_is_deterministic_when_library_exceeds_limit() {
        let mut tracks = sample_snapshot();
        for id in 4..=40u32 {
            tracks.push(McpIndexedTrack {
                id,
                artist: format!("Artist {id}"),
                album_artist: format!("Artist {id}"),
                title: format!("Track {id}"),
                album: "Compilation".to_string(),
                genre: Some("Pop".to_string()),
                year: Some(2015),
                bpm: Some(110),
                key: None,
                duration_secs: Some(200),
                format: "MP3".to_string(),
                file_path: format!("/tmp/isolated/track-{id}.mp3"),
                lyrics_excerpt: None,
                artwork_url: None,
                local_artwork_path: None,
                embedded_artwork_path: None,
            });
        }

        let (selected_a, truncated_a) = select_context_tracks(&tracks, "House Daft Punk", 10);
        let (selected_b, truncated_b) = select_context_tracks(&tracks, "House Daft Punk", 10);
        assert!(truncated_a);
        assert!(truncated_b);
        assert_eq!(selected_a.len(), 10);
        assert_eq!(
            selected_a.iter().map(|t| t.id).collect::<Vec<_>>(),
            selected_b.iter().map(|t| t.id).collect::<Vec<_>>()
        );
        assert!(
            selected_a.iter().any(|t| t.id == 1),
            "Daft Punk House track must be prioritized into truncated context"
        );
    }

    #[tokio::test]
    async fn ai_generate_playlist_proposal_works_when_mcp_server_is_stopped() {
        use crate::mcp::McpRuntimeState;
        use crate::models::{AudioTrackItem, MetadataSource, TrackMetadata, TrackStatus};

        // 1. Etat MCP arrete par defaut (serveur jamais demarre)
        let mcp_state = McpRuntimeState::default();
        assert!(!mcp_state.get_status().active);

        // 2. Synchronisation du snapshot bibliotheque meme avec MCP OFF
        let synced = mcp_state.sync_library_snapshot(&[
            AudioTrackItem {
                id: "track-1".to_string(),
                source_path: "/tmp/isolated/lady-gaga-do-what-u-want.m4a".to_string(),
                file_name: "01 Do What U Want.m4a".to_string(),
                parent_folder: "/tmp/isolated".to_string(),
                extension: "m4a".to_string(),
                size_bytes: 5_000_000,
                has_protected_keyword: false,
                status: TrackStatus::Completed,
                metadata: Some(TrackMetadata {
                    title: "Do What U Want".to_string(),
                    artist: "Lady Gaga".to_string(),
                    album_artist: "Lady Gaga".to_string(),
                    album: "ARTPOP".to_string(),
                    track_number: Some(7),
                    track_total: Some(15),
                    disc_number: Some(1),
                    disc_total: Some(1),
                    year: Some(2013),
                    genre: Some("Pop".to_string()),
                    artwork_url: None,
                    is_compilation: false,
                    source: Some(MetadataSource::AppleMusic),
                    lyrics: None,
                    synced_lyrics: None,
                    bpm: Some(98),
                    initial_key: Some("10B".to_string()),
                }),
                exported_path: None,
                local_artwork_path: None,
                embedded_artwork_path: None,
                review_reason: None,
                candidates: Vec::new(),
                last_query_used: None,
                duration_secs: Some(227),
                bitrate_kbps: Some(256),
                sample_rate_hz: Some(44100),
                bit_depth: None,
            },
            AudioTrackItem {
                id: "track-2".to_string(),
                source_path: "/tmp/isolated/tony-bennett-lady-is-a-tramp.flac".to_string(),
                file_name: "01 The Lady Is A Tramp (Ft. Lady Gaga).flac".to_string(),
                parent_folder: "/tmp/isolated".to_string(),
                extension: "flac".to_string(),
                size_bytes: 22_000_000,
                has_protected_keyword: false,
                status: TrackStatus::Completed,
                metadata: Some(TrackMetadata {
                    title: "The Lady Is A Tramp (feat. Lady Gaga)".to_string(),
                    artist: "Tony Bennett".to_string(),
                    album_artist: "Tony Bennett".to_string(),
                    album: "Duets II".to_string(),
                    track_number: Some(1),
                    track_total: Some(17),
                    disc_number: Some(1),
                    disc_total: Some(1),
                    year: Some(2011),
                    genre: Some("Jazz".to_string()),
                    artwork_url: None,
                    is_compilation: false,
                    source: Some(MetadataSource::AppleMusic),
                    lyrics: None,
                    synced_lyrics: None,
                    bpm: Some(132),
                    initial_key: Some("8B".to_string()),
                }),
                exported_path: None,
                local_artwork_path: None,
                embedded_artwork_path: None,
                review_reason: None,
                candidates: Vec::new(),
                last_query_used: None,
                duration_secs: Some(198),
                bitrate_kbps: Some(950),
                sample_rate_hz: Some(44100),
                bit_depth: None,
            },
        ]);
        assert_eq!(synced, 2);
        assert!(!mcp_state.get_status().active, "MCP server must remain OFF");

        let snapshot = mcp_state.snapshot_tracks();
        assert_eq!(snapshot.len(), 2);

        // 3. Reponse simulant un modele reasoning LM Studio (<think>...</think> + JSON)
        let (base_url, shutdown) = spawn_mock_lm_server(MockLmState {
            models: vec!["qwen3-8b".to_string()],
            chat_status: StatusCode::OK,
            chat_body: json!({
                "choices": [{
                    "message": {
                        "role": "assistant",
                        "content": "<think>Analyse {id: 999} puis selection Lady Gaga.</think>\n{\"name\":\"Lady Gaga & Jazz\",\"description\":\"Selection pop et duo jazz.\",\"reasoning\":\"Coherence vocale.\",\"track_ids\":[1, 2]}"
                    }
                }]
            }),
            expected_bearer: None,
            captured_chat_payload: None,
        })
        .await;

        let config = AiConfig {
            provider: AiProvider::LmStudio,
            base_url,
            model: "qwen3-8b".to_string(),
            max_tracks_context: 250,
        };

        let proposal = generate_playlist_proposal_with_key(
            &config,
            None,
            "Sélection Lady Gaga pop et jazz",
            &snapshot,
            Some("fr"),
        )
        .await
        .expect("AI playlist generation must work with MCP OFF");

        assert_eq!(proposal.name, "Lady Gaga & Jazz");
        assert_eq!(proposal.track_ids, vec![1, 2]);
        assert_eq!(proposal.tracks.len(), 2);
        assert!(!mcp_state.get_status().active);

        let _ = shutdown.send(());
    }

    #[test]
    fn system_prompt_is_neutral_without_thematic_bias_and_never_marks_pop_as_no_lyrics() {
        let prompt = build_system_prompt();
        let lower = prompt.to_lowercase();
        assert!(
            !lower.contains("sans paroles")
                && !lower.contains("instrumental")
                && !lower.contains("rap")
                && !lower.contains("pop")
                && !lower.contains("chill"),
            "system prompt must not contain thematic anchor examples that bias small 7B/8B models: {prompt}"
        );
        assert!(
            prompt.contains("dans la langue de la consigne utilisateur"),
            "system prompt must enforce user language"
        );
        assert!(
            prompt.contains("ui_language"),
            "system prompt must mention ui_language fallback for short/ambiguous prompts"
        );
        assert!(
            prompt.contains("track_ids: []"),
            "system prompt must explain empty selection rule"
        );

        // Une chanson Pop sans paroles téléchargées ne doit JAMAIS être marquée paroles:"non" ni instrumental:true
        let pop_without_lyrics = McpIndexedTrack {
            id: 10,
            artist: "Lady Gaga".to_string(),
            album_artist: "Lady Gaga".to_string(),
            title: "Do What U Want".to_string(),
            album: "ARTPOP".to_string(),
            genre: Some("Pop".to_string()),
            year: Some(2013),
            bpm: Some(98),
            key: None,
            duration_secs: Some(227),
            format: "M4A".to_string(),
            file_path: "/tmp/isolated/lady-gaga.m4a".to_string(),
            lyrics_excerpt: None,
            artwork_url: None,
            local_artwork_path: None,
            embedded_artwork_path: None,
        };
        let serialized_pop = serialize_track_for_llm(&pop_without_lyrics);
        assert!(serialized_pop.get("paroles").is_none());
        assert!(serialized_pop.get("instrumental").is_none());
        assert!(serialized_pop.get("hints").is_none());

        // Une piste Soundtrack / Instrumental fiable reçoit bien instrumental:true
        let mut soundtrack_track = sample_snapshot()[0].clone();
        soundtrack_track.title = "Unity".to_string();
        soundtrack_track.album = "Assassin's Creed Unity (Original Game Soundtrack)".to_string();
        soundtrack_track.genre = Some("Soundtrack".to_string());
        soundtrack_track.lyrics_excerpt = None;
        let serialized_ost = serialize_track_for_llm(&soundtrack_track);
        assert!(serialized_ost.get("paroles").is_none());
        assert_eq!(serialized_ost["instrumental"], json!(true));
        assert_eq!(serialized_ost["hints"], json!(["soundtrack"]));

        // Une piste avec paroles chargées reçoit paroles:"oui"
        let mut vocal_track = sample_snapshot()[0].clone();
        vocal_track.lyrics_excerpt = Some("One more time, we're gonna celebrate".to_string());
        let serialized_vocal = serialize_track_for_llm(&vocal_track);
        assert_eq!(serialized_vocal["paroles"], "oui");
        assert!(serialized_vocal.get("instrumental").is_none());
    }

    #[tokio::test]
    async fn handles_single_track_and_empty_track_proposals_cleanly() {
        let snapshot = sample_snapshot();

        // 1. Proposition à 1 seule piste pertinente (ex. Focus sans paroles)
        let (single_url, shutdown_single) = spawn_mock_lm_server(MockLmState {
            models: vec!["mistral-7b".to_string()],
            chat_status: StatusCode::OK,
            chat_body: json!({
                "choices": [{
                    "message": {
                        "role": "assistant",
                        "content": "{\"name\":\"Focus Instrumental\",\"description\":\"Une seule piste instrumentale adaptée.\",\"reasoning\":\"Seule la piste 2 est purement instrumentale.\",\"track_ids\":[2]}"
                    }
                }]
            }),
            expected_bearer: None,
            captured_chat_payload: None,
        })
        .await;

        let single_cfg = AiConfig {
            provider: AiProvider::LmStudio,
            base_url: single_url,
            model: "mistral-7b".to_string(),
            max_tracks_context: 250,
        };
        let single_prop = generate_playlist_proposal_with_key(
            &single_cfg,
            None,
            "Focus sans paroles",
            &snapshot,
            None,
        )
        .await
        .expect("1-track proposal must succeed cleanly");
        assert_eq!(single_prop.track_ids, vec![2]);
        assert_eq!(single_prop.tracks.len(), 1);
        assert_eq!(single_prop.name, "Focus Instrumental");
        let _ = shutdown_single.send(());

        // 2. Proposition honnête à 0 piste (track_ids: []) sans erreur ni crash
        let (empty_url, shutdown_empty) = spawn_mock_lm_server(MockLmState {
            models: vec!["mistral-7b".to_string()],
            chat_status: StatusCode::OK,
            chat_body: json!({
                "choices": [{
                    "message": {
                        "role": "assistant",
                        "content": "{\"name\":\"Aucune piste instrumentale\",\"description\":\"Aucun morceau sans paroles détecté.\",\"reasoning\":\"Toutes les pistes disponibles comportent des paroles ou sont orientées club vocal.\",\"track_ids\":[]}"
                    }
                }]
            }),
            expected_bearer: None,
            captured_chat_payload: None,
        })
        .await;

        let empty_cfg = AiConfig {
            provider: AiProvider::LmStudio,
            base_url: empty_url,
            model: "mistral-7b".to_string(),
            max_tracks_context: 250,
        };
        let empty_prop = generate_playlist_proposal_with_key(
            &empty_cfg,
            None,
            "Focus sans paroles",
            &snapshot,
            None,
        )
        .await
        .expect("honest 0-track proposal must return Ok with reasoning");
        assert!(empty_prop.tracks.is_empty());
        assert!(empty_prop.track_ids.is_empty());
        assert!(empty_prop.rejected_ids.is_empty());
        assert!(empty_prop.reasoning.contains("paroles"));
        let _ = shutdown_empty.send(());
    }

    #[test]
    fn ui_language_normalization_and_serde_default_are_backward_compatible() {
        assert_eq!(normalize_ui_language(None), "fr");
        assert_eq!(normalize_ui_language(Some("")), "fr");
        assert_eq!(normalize_ui_language(Some("fr")), "fr");
        assert_eq!(normalize_ui_language(Some("FR-fr")), "fr");
        assert_eq!(normalize_ui_language(Some("de")), "fr");
        assert_eq!(normalize_ui_language(Some("en")), "en");
        assert_eq!(normalize_ui_language(Some("EN")), "en");
        assert_eq!(normalize_ui_language(Some("en-US")), "en");
        assert_eq!(normalize_ui_language(Some("en_GB")), "en");

        let omitted: AiLanguageContext =
            serde_json::from_str("{}").expect("empty object must deserialize via serde(default)");
        assert_eq!(omitted.ui_language, None);
        let english: AiLanguageContext = serde_json::from_str("{\"uiLanguage\":\"en\"}")
            .expect("camelCase uiLanguage must deserialize");
        assert_eq!(english.ui_language.as_deref(), Some("en"));

        let user_prompt_en = build_user_prompt("128 BPM", Some("en"), 3, 3, "[]");
        assert!(user_prompt_en.contains("English (en)"));
        let user_prompt_fr = build_user_prompt("128 BPM", None, 3, 3, "[]");
        assert!(user_prompt_fr.contains("français (fr)"));
    }

    #[tokio::test]
    async fn generate_proposal_forwards_ui_language_fallback_in_chat_payload() {
        let captured = Arc::new(Mutex::new(None));
        let (base_url, shutdown) = spawn_mock_lm_server(MockLmState {
            models: vec!["qwen2.5-7b-instruct".to_string()],
            chat_status: StatusCode::OK,
            chat_body: json!({
                "choices": [{
                    "message": {
                        "role": "assistant",
                        "content": "{\"name\":\"\",\"description\":\"\",\"reasoning\":\"\",\"track_ids\":[]}"
                    }
                }]
            }),
            expected_bearer: None,
            captured_chat_payload: Some(Arc::clone(&captured)),
        })
        .await;

        let config = AiConfig {
            provider: AiProvider::LmStudio,
            base_url,
            model: "qwen2.5-7b-instruct".to_string(),
            max_tracks_context: 250,
        };

        let proposal = generate_playlist_proposal_with_key(
            &config,
            None,
            "128 BPM",
            &sample_snapshot(),
            Some("en"),
        )
        .await
        .expect("proposal with ui_language=en should succeed");

        // Fallback strings when LLM returns empty fields must follow ui_language
        assert_eq!(proposal.name, "No matching tracks");
        assert!(proposal.reasoning.contains("No tracks"));

        let payload = captured
            .lock()
            .expect("lock captured payload")
            .clone()
            .expect("chat payload must be captured");
        let messages = payload["messages"]
            .as_array()
            .expect("messages array in chat payload");
        let system_content = messages[0]["content"].as_str().unwrap_or("");
        let user_content = messages[1]["content"].as_str().unwrap_or("");

        assert!(system_content.contains("ui_language"));
        assert!(user_content.contains("English (en)"));

        let _ = shutdown.send(());
    }
}
