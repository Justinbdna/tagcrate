import type { Language } from "./index.ts";

type Rule = readonly [RegExp, (m: RegExpMatchArray) => string];

/**
 * Messages de statut / d'erreur construits côté Rust (en français).
 * Localisés au rendu (jamais figés dans un state) afin de suivre
 * instantanément un changement Français ↔ English.
 * Les messages inconnus sont renvoyés tels quels.
 */
const RULES: readonly Rule[] = [
  // Revue / lookup
  [/^À réviser$/, () => "Needs review"],
  [/^Suggestions disponibles$/, () => "Suggestions available"],
  [/^Protégé$/, () => "Protected"],
  [/^Mot-clé protégé$/, () => "Protected keyword"],
  [/^Tier 2 traité$/, () => "Tier 2 processed"],
  [
    /^Version protégée \(« (.+?) »\) · Suggestions disponibles$/,
    (m) => `Protected version (“${m[1]}”) · Suggestions available`,
  ],
  [
    /^Version protégée \(« (.+?) »\) · À réviser \(yt-dlp absent\)$/,
    (m) => `Protected version (“${m[1]}”) · Needs review (yt-dlp missing)`,
  ],
  [
    /^Version protégée \(« (.+?) »\) · À réviser$/,
    (m) => `Protected version (“${m[1]}”) · Needs review`,
  ],
  [
    /^Version protégée \(« (.+?) »\) — à vérifier\.?$/,
    (m) => `Protected version (“${m[1]}”) — check manually`,
  ],
  [
    /^Album live local protégé contre l'éclatement studio — à vérifier\.?$/,
    () => "Local live album protected from studio scattering — check manually",
  ],
  [
    /^Impossible d'extraire un titre exploitable depuis le fichier\.$/,
    () => "Couldn't extract a usable title from the file.",
  ],
  // Doublons
  [/^Même artiste & titre identifiés$/, () => "Same identified artist & title"],
  [
    /^Nom normalisé identique \(variante \/ copie\)$/,
    () => "Identical normalized name (variant / copy)",
  ],
  [/^Nom de fichier nettoyé identique$/, () => "Identical cleaned file name"],
  // Assistant IA
  [
    /^Délai d'attente dépassé \((\d+) s\) en contactant (.+)\.$/,
    (m) => `Timed out (${m[1]} s) while contacting ${m[2]}.`,
  ],
  [
    /^LM Studio local n'est pas joignable sur (\S+)\. Vérifiez que LM Studio est ouvert et que le serveur local \(Local Server\) est démarré\.$/,
    (m) =>
      `Local LM Studio is unreachable at ${m[1]}. Make sure LM Studio is open and the Local Server is running.`,
  ],
  [
    /^Aucune clé API enregistrée pour (.+?)\. Enregistrez votre clé dans le coffre-fort système avant de tester\.$/,
    (m) =>
      `No API key saved for ${m[1]}. Save your key in the system vault before testing.`,
  ],
  [
    /^Aucune clé API enregistrée pour (.+?)\. Ajoutez votre clé dans Paramètres → Assistant IA\.$/,
    (m) => `No API key saved for ${m[1]}. Add your key in Settings → AI Assistant.`,
  ],
  [
    /^Authentification refusée \(HTTP 401\/403\)\. Vérifiez votre clé API enregistrée dans le coffre-fort\.$/,
    () =>
      "Authentication denied (HTTP 401/403). Check the API key saved in the vault.",
  ],
  [
    /^Authentification refusée \(HTTP 401\/403\)\. Vérifiez votre clé API dans Paramètres → Assistant IA\.$/,
    () =>
      "Authentication denied (HTTP 401/403). Check your API key in Settings → AI Assistant.",
  ],
  [
    /^Endpoint \/models introuvable \(HTTP 404\) sur (.+?)\. Vérifiez que l'URL se termine bien par \/v1\.$/,
    (m) =>
      `/models endpoint not found (HTTP 404) at ${m[1]}. Make sure the URL ends with /v1.`,
  ],
  [
    /^Endpoint \/chat\/completions introuvable \(HTTP 404\) sur (.+?)\. Vérifiez l'URL ou le nom du modèle\.$/,
    (m) =>
      `/chat/completions endpoint not found (HTTP 404) at ${m[1]}. Check the URL or model name.`,
  ],
  [
    /^Limite de requêtes atteinte \(HTTP 429\)\. Réessayez dans quelques instants\.$/,
    () => "Rate limit reached (HTTP 429). Try again in a moment.",
  ],
  [
    /^Le serveur IA a (?:répondu|retourné une erreur) HTTP (\d+) : ([\s\S]+)$/,
    (m) => `The AI server returned HTTP ${m[1]}: ${m[2]}`,
  ],
  [
    /^Le serveur IA a (?:répondu avec|retourné) une erreur HTTP (\d+)\.$/,
    (m) => `The AI server returned HTTP error ${m[1]}.`,
  ],
  [
    /^Réponse \/models invalide \(JSON attendu\)\. Vérifiez l'URL du serveur OpenAI-compatible\.$/,
    () =>
      "Invalid /models response (JSON expected). Check the OpenAI-compatible server URL.",
  ],
  [
    /^Le serveur IA a renvoyé une réponse HTTP non-JSON\. Vérifiez que l'endpoint est bien compatible OpenAI\.$/,
    () =>
      "The AI server returned a non-JSON HTTP response. Make sure the endpoint is OpenAI-compatible.",
  ],
  [
    /^La réponse du serveur IA ne contient aucun contenu exploitable \(`choices\[0\]\.message\.content`\)\.$/,
    () =>
      "The AI server response has no usable content (`choices[0].message.content`).",
  ],
  [
    /^Connecté à LM Studio, mais aucun modèle n'est actuellement chargé\.$/,
    () => "Connected to LM Studio, but no model is currently loaded.",
  ],
  [
    /^Connecté à (.+?) \((\d+) ms\), aucun modèle listé par \/models\.$/,
    (m) => `Connected to ${m[1]} (${m[2]} ms), no model listed by /models.`,
  ],
  [/^LM Studio local ne nécessite aucune clé API\.$/, () => "Local LM Studio doesn't need an API key."],
  [/^La clé API ne peut pas être vide\.$/, () => "The API key can't be empty."],
  [
    /^Le modèle IA a renvoyé une réponse vide\.$/,
    () => "The AI model returned an empty response.",
  ],
  [
    /^La réponse du modèle IA n'est pas un JSON exploitable\. Vérifiez le modèle sélectionné ou reformulez votre consigne\.$/,
    () =>
      "The AI model response isn't usable JSON. Check the selected model or rephrase your prompt.",
  ],
  [
    /^Le modèle IA n'a renvoyé aucun ID valide de votre bibliothèque \((\d+) identifiant\(s\) inexistant\(s\) écarté\(s\)\)\. Reformulez votre demande ou changez de modèle\.$/,
    (m) =>
      `The AI model returned no valid ID from your library (${m[1]} nonexistent ID(s) discarded). Rephrase your request or switch model.`,
  ],
  [
    /^Décrivez l'ambiance ou le thème souhaité avant de lancer l'IA\.$/,
    () => "Describe the mood or theme you want before running the AI.",
  ],
  [
    /^Votre consigne est trop longue \(maximum (\d+) caractères\)\.$/,
    (m) => `Your prompt is too long (maximum ${m[1]} characters).`,
  ],
  [
    /^Votre bibliothèque audio est vide\. Importez des morceaux avant de générer une playlist IA\.$/,
    () => "Your audio library is empty. Import tracks before generating an AI playlist.",
  ],
  [
    /^Aucun modèle n'est actuellement chargé dans LM Studio\. Chargez un modèle ou indiquez son identifiant dans les Paramètres\.$/,
    () =>
      "No model is currently loaded in LM Studio. Load a model or enter its ID in Settings.",
  ],
  [
    /^Aucun modèle IA n'est sélectionné\. Indiquez un identifiant de modèle dans Paramètres → Assistant IA\.$/,
    () => "No AI model selected. Enter a model ID in Settings → AI Assistant.",
  ],
  [
    /^Impossible de préparer l'index bibliothèque pour l'IA : ([\s\S]+)$/,
    (m) => `Couldn't prepare the library index for the AI: ${m[1]}`,
  ],
  // Tonalité
  [
    /^FFmpeg introuvable : installez FFmpeg depuis Paramètres → Composants essentiels pour détecter la tonalité\.$/,
    () =>
      "FFmpeg not found: install FFmpeg from Settings → Essential Components to detect the key.",
  ],
  [
    /^Impossible d'exécuter FFmpeg pour l'analyse de tonalité : ([\s\S]+)$/,
    (m) => `Couldn't run FFmpeg for key analysis: ${m[1]}`,
  ],
  [
    /^Échec FFmpeg lors de l'analyse de tonalité(?: \(code (.+?)\))?\.?(?: : ([\s\S]+))?$/,
    (m) =>
      `FFmpeg failed during key analysis${m[1] ? ` (code ${m[1]})` : ""}${m[2] ? `: ${m[2]}` : "."}`,
  ],
  // Composants (progression)
  [/^Téléchargement de (.+?) \((\d+)%\)…$/, (m) => `Downloading ${m[1]} (${m[2]}%)…`],
  [/^Téléchargement de (.+?)…$/, (m) => `Downloading ${m[1]}…`],
  [/^Vérification SHA-256 \((.+?)\)…$/, (m) => `Verifying SHA-256 (${m[1]})…`],
  [/^Vérification SHA-256…$/, () => "Verifying SHA-256…"],
  [/^Installation de (.+?)…$/, (m) => `Installing ${m[1]}…`],
  [/^Extraction de (.+?)…$/, (m) => `Extracting ${m[1]}…`],
  [/^(yt-dlp|FFmpeg) prêt$/, (m) => `${m[1]} ready`],
  [
    /^Impossible d'installer (.+?) : ([\s\S]+)$/,
    (m) => `Couldn't install ${m[1]}: ${m[2]}`,
  ],
  [
    /^Erreur réseau lors du téléchargement de (.+?) : ([\s\S]+)$/,
    (m) => `Network error while downloading ${m[1]}: ${m[2]}`,
  ],
  [
    /^Échec du téléchargement de (.+?) \(HTTP (\d+)\)\.?$/,
    (m) => `Download of ${m[1]} failed (HTTP ${m[2]}).`,
  ],
  [
    /^Échec de vérification d'intégrité SHA-256 \(attendu (.+?), obtenu (.+?)\)\.$/,
    (m) => `SHA-256 integrity check failed (expected ${m[1]}, got ${m[2]}).`,
  ],
  // Fournisseurs de métadonnées
  [
    /^API (Apple Music|Deezer|Discogs|MusicBrainz)(?: \((.+?)\))? a répondu avec le statut HTTP (.+)$/,
    (m) =>
      `${m[1]} API${m[2] ? ` (${m[2]})` : ""} responded with HTTP status ${m[3]}`,
  ],
  [
    /^Erreur réseau (?:lookup )?(Apple Music|Deezer|Discogs|MusicBrainz)(?: \((.+?)\))? : ([\s\S]+)$/,
    (m) => `${m[1]} network error${m[2] ? ` (${m[2]})` : ""}: ${m[3]}`,
  ],
  [
    /^Réponse JSON (?:artiste |lookup )?(Apple Music|Deezer|Discogs|MusicBrainz) invalide : ([\s\S]+)$/,
    (m) => `Invalid ${m[1]} JSON response: ${m[2]}`,
  ],
  [
    /^Impossible de lire la réponse (Deezer|Discogs|MusicBrainz) : ([\s\S]+)$/,
    (m) => `Couldn't read the ${m[1]} response: ${m[2]}`,
  ],
  [
    /^Impossible d'initialiser le client HTTP(?: (\w+))? : ([\s\S]+)$/,
    (m) => `Couldn't initialize the${m[1] ? ` ${m[1]}` : ""} HTTP client: ${m[2]}`,
  ],
  [
    /^Token Discogs non configuré : ajoutez DISCOGS_TOKEN dans Paramètres\.$/,
    () => "Discogs token not configured: add DISCOGS_TOKEN in Settings.",
  ],
  [
    /^Timeout yt-dlp après (\d+)s lors de la recherche YouTube \/ SoundCloud\.$/,
    (m) => `yt-dlp timed out after ${m[1]}s while searching YouTube / SoundCloud.`,
  ],
  [/^Erreur yt-dlp : ([\s\S]+)$/, (m) => `yt-dlp error: ${m[1]}`],
  [
    /^Erreur lors du téléchargement de la pochette : ([\s\S]+)$/,
    (m) => `Error while downloading the artwork: ${m[1]}`,
  ],
  [
    /^Échec du téléchargement de la pochette \(HTTP (\d+)\)$/,
    (m) => `Artwork download failed (HTTP ${m[1]})`,
  ],
  [/^Pochette téléchargée vide\.$/, () => "Downloaded artwork is empty."],
  // Système de fichiers / Tauri
  [
    /^Impossible d'ouvrir le dossier d'export : ([\s\S]+)$/,
    (m) => `Couldn't open the export folder: ${m[1]}`,
  ],
  [
    /^Impossible de préparer le dossier d'export (.+?) : ([\s\S]+)$/,
    (m) => `Couldn't prepare the export folder ${m[1]}: ${m[2]}`,
  ],
  [/^Chemin du fichier exporté vide\.$/, () => "Exported file path is empty."],
  [
    /^Le fichier exporté est introuvable : ([\s\S]+)$/,
    (m) => `The exported file can't be found: ${m[1]}`,
  ],
  [
    /^Impossible d'ouvrir (?:le Finder|l'Explorateur Windows|le gestionnaire de fichiers) : ([\s\S]+)$/,
    (m) => `Couldn't open the file manager: ${m[1]}`,
  ],
  [
    /^Le Finder n'a pas pu révéler le fichier : ([\s\S]+)$/,
    (m) => `Finder couldn't reveal the file: ${m[1]}`,
  ],
  [
    /^Impossible d'ouvrir le dossier parent : ([\s\S]+)$/,
    (m) => `Couldn't open the parent folder: ${m[1]}`,
  ],
  [
    /^Impossible d'appliquer l'effet DWM Windows : ([\s\S]+)$/,
    (m) => `Couldn't apply the Windows DWM effect: ${m[1]}`,
  ],
  [
    /^Impossible de résoudre le dossier Documents : ([\s\S]+)$/,
    (m) => `Couldn't resolve the Documents folder: ${m[1]}`,
  ],
  [
    /^Erreur lors du diagnostic des dépendances : ([\s\S]+)$/,
    (m) => `Error while diagnosing dependencies: ${m[1]}`,
  ],
  [
    /^Erreur interne (?:du scanner audio|de lecture des tags|d'export|de lecture pochette|de sauvegarde cache\.json|de suppression cache\.json|d'analyse de tonalité|de suppression du composant) : ([\s\S]+)$/,
    (m) => `Internal error: ${m[1]}`,
  ],
  [
    /^Erreur interne (?:de |d')[^:]+ : ([\s\S]+)$/,
    (m) => `Internal error: ${m[1]}`,
  ],
  [
    /^Erreur lors (?:de la purge du cache de miniatures|du nettoyage des miniatures) : ([\s\S]+)$/,
    (m) => `Thumbnail cache error: ${m[1]}`,
  ],
];

/**
 * Traduit un message backend (français) vers l'anglais quand la langue active est `en`.
 * En français, ou pour tout message inconnu, le texte d'origine est conservé.
 */
export function localizeBackendMessage(
  message: string | null | undefined,
  language: Language,
): string {
  if (!message) return message ?? "";
  if (language !== "en") return message;
  const trimmed = message.trim();
  for (const [pattern, render] of RULES) {
    const match = trimmed.match(pattern);
    if (match) return render(match);
  }
  return message;
}
