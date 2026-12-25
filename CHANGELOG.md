# Changelog

Toutes les évolutions notables de **TagCrate** (anciennement Tagmaster DJ) sont documentées dans ce fichier.

---

## [0.6.1] - 2026-12-21

### Ajouté
- **Contrôle du volume & mute (`#78`, PR `#80`)** : nouvelle carte `Volume` épurée (Apple HIG) dans *Paramètres* avec bouton mute/unmute intégré au curseur, volume par défaut confortable à 65 %, persistance locale (`localStorage`) et synchronisation en temps réel sur tous les lecteurs de pré-écoute.
- **Support multilingue Français / Anglais (`#79`, PR `#81`)** : architecture i18n typée (`769` clés FR/EN à parité stricte), sélecteur Apple HIG instantané sans rechargement dans *Paramètres*, traduction au rendu des messages et erreurs backend Rust (`backendMessages.ts`), purge des erreurs transitoires au changement de langue et transmission de la langue active (`ui_language`) à l'Assistant IA.

### Corrigé
- **Messages dynamiques & pré-écoute** : élimination des fuites de chaînes françaises sur les états dynamiques (bannière de test de connexion Assistant IA, statut de reprise de session et tooltips) en mode `English`, et suppression de tout pic de volume à 100 % au démarrage d'une lecture.

## [0.6.0] — 2026-12-20

### Ajouté — Playlists, Connecteur Agentique (MCP) & Assistant IA
- **Vue `Playlists` native éditable & export `.m3u8` blindé** (#69, #73, #75) :
  - Gestion complète des playlists locales dans `playlists.json` (création, renommage, description, suppression, réorganisation des playlists et des pistes, ajout depuis la Bibliothèque ou la File de révision).
  - **Édition de playlist & pochette personnalisée** : modale d'édition (`Nom`, `Description`, photo carrée JPEG 600 px stockée localement avec validation `png`/`jpg`/`jpeg`/`webp`, réinitialisation vers la pochette automatique et purge disque automatique).
  - **Drag-and-drop animé** : carte fantôme flottante (`translate3d`) sous le curseur pour les pistes et playlists, élément source atténué, barre d'insertion bleue avec pastille d'ancrage et transfert par dépôt sur la colonne de gauche.
  - **Export `.m3u8` durci** : mode **`iTunes / Musique`** (`#EXTM3U`, `#PLAYLIST:`, `#EXTINF:`, chemins absolus UTF-8 propres) et mode **`Sony PSP / Relatif`** (minimaliste sans `#PLAYLIST:`, chemins relatifs POSIX `/` sans antislash ni caractères FAT32 interdits, noms de fichiers assainis).
- **Connecteur Agentique (MCP) natif** (#70, #74, #75) :
  - Serveur MCP local Streamable HTTP (`axum` sur `127.0.0.1:47832/mcp`, désactivé par défaut) exposant `list_library_tracks`, `search_library_tracks`, `list_playlists`, `create_playlist`, `add_tracks_to_playlist` et `export_playlist_m3u8` sans jamais modifier les fichiers audio originaux.
  - Sélecteur de format JSON double dans **Paramètres → Connecteur Agentique (MCP)** : **`Antigravity`** (`serverUrl`) et **`Standard MCP (url)`** (Claude Desktop, Claude Code, Cursor, Hermes…), aide de connexion dépliable, gestion des sessions actives et export manuel de l'index bibliothèque (`JSON` / `CSV`).
- **Assistant IA (Local & API)** (#67, #75) :
  - Génération de propositions de playlists guidée par le snapshot bibliothèque Rust (avec lecture préalable des tags déjà présents sur disque et du nom de fichier avant identification en ligne, indépendant de l'état du serveur MCP).
  - Support natif de **LM Studio (Local)** sans clé API et du mode **BYOK** (**OpenAI**, **OpenRouter**, **Compatible OpenAI**) avec clés stockées exclusivement dans le coffre-fort natif OS (`keyring`), zéro secret en clair sur disque.
  - Modale `Générer une playlist avec l'IA` avec sélecteur défilant de 15 genres, prompt système neutre sans biais thématique, verrouillage de la langue utilisateur, filtrage strict des IDs hallucinés et écran de prévisualisation avant création.

### Amélioré & Corrigé — Nomenclature Phase 1, `Various Artists` & Polish Apple HIG
- **Nomenclature Phase 1, Pochettes 1000×1000 & fix `Various Artists`** (#68, #71, #72, #75) :
  - Règles strictes `TPE1`/`TPE2`/`TIT2`/`TALB`, déduplication des `(feat. ...)` placés avant les mentions de version/remix, pochettes maîtres `1000×1000` (sans upscale), 5 formats d'export (`Original`, `FLAC`, `M4A / ALAC`, `M4A / AAC`, `MP3 320k`) et stockage `keyring` pour la clé Genius.
  - **Correction faux positif `Various Artists`** : scoring API Apple Music / Deezer / MusicBrainz pénalisant les compilations multi-artistes face aux albums studio/EP/singles de l'artiste principal ; `TPE2 = Various Artists` (`TCMP=1`) réservé aux vraies compilations avérées.
- **Polish UI Apple HIG, Micro-animations & Stabilisation QA** (#71, #75) :
  - Conservation intégrale du Liquid Glass / DWM (`sync_window_appearance`) et opacité de `DragOverlay.tsx` (>= 95 %).
  - Renommage latéral `Doublons`, checkboxes custom arrondies (`1 sélection` / `N sélections`), badges `FORMAT` en pilules arrondies, notifications ancrées en bas-droite, tooltips d'aide dans **Paramètres** et séparation claire entre `Mode Pro / DJ` et les outils IA/MCP.
  - Micro-animations GPU-only (`transform`, `opacity`, `150–220ms`) sur modales, popovers, toasts, coches et guides dépliables avec respect global de `@media (prefers-reduced-motion: reduce)`.

### Qualité
- **129 tests unitaires & E2E Rust** (incluant nomenclature `ffprobe`, `Various Artists`, MCP HTTP réel, Assistant IA mock HTTP, `.m3u8` iTunes/PSP et pipeline audio/cover temporaire isolé), `cargo clippy --all-targets -- -D warnings`, `cargo check --release`, `npx tsc --noEmit` et `npm run build` validés à **0 erreur, 0 warning**.

---

## [0.5.0] — 2026-11-29

### Ajouté — Audio & DJ Pro
- **Détection & tag de tonalité musicale (`Key` / `Camelot Wheel`)** (#41) :
  - Moteur DSP en Rust pur (`rustfft` 6.4) : décodage PCM f32 mono `22050 Hz` (extrait central 45 s), chromagramme 12 demi-tons (`65 Hz – 2000 Hz`) et classification tonale Krumhansl-Schmuckler avec table bijective complète des 24 tonalités (`1A–12A`, `1B–12B`).
  - Lecture et écriture via `lofty` dans `TKEY` (ID3v2 MP3), `----:com.apple.iTunes:initialkey` (MP4/M4A) et `INITIALKEY` (FLAC/Vorbis).
  - Réglage **Notation tonalité (Key)** (`Camelot (8A)` / `Classique (Am)`) dans **Paramètres**, champ d'édition + bouton de détection locale dans **File de révision**, et badge inline dans la file.
- **Normalisation audio ReplayGain / LUFS à l'export** (#40) :
  - Sélecteur **Normalisation audio** (`Désactivée` par défaut | `ReplayGain (Tags)` | `Normaliser (LUFS)`) dans **Paramètres → Profil matériel & Audio** (`-14.0 LUFS` Standard, `-16.0 LUFS` iPod/PSP, True Peak `-1.0 dBTP`).
  - Mode **ReplayGain** non destructif (`REPLAYGAIN_TRACK_GAIN` / `REPLAYGAIN_TRACK_PEAK` sur MP3, M4A, FLAC) ; mode **Normaliser (LUFS)** 2 passes FFmpeg lors d'un ré-encodage (`MP3 320k`, `iPod`, `PSP`) avec repli non destructif en `Standard + Original`.

### Performance & UX (Bibliothèques massives 5 000–20 000+ pistes)
- **Pipeline d'identification asynchrone à 2 files (Tier 1 / Tier 2)** (#42) :
  - Séparation des sources rapides (`Cache` / `Apple Music` / `Deezer`) et des sources lentes (`MusicBrainz` ≤ 1 req/s / `Discogs` / `yt-dlp`) avec regroupement des événements de progression (`pipeline://progress-batch`, 60 ms / 16 événements).
- **Virtualisation DOM de la liste Bibliothèque** (#43) :
  - Intégration de `@tanstack/react-virtual` dans `TrackQueueList.tsx` maintenant un nombre constant de nœuds DOM (~25–35 lignes montées) sur 20 000+ pistes, en conservant le design Liquid Glass et le responsive `960×640`.
- **QA gros lots & finition macOS** :
  - Exclusion des dossiers génériques vrac (`all music`, `MediaHuman*`) dans les requêtes de recherche, bouton explicite **Arrêter** sur l'identification par lot (`cancel_batch_lookup`), fallback de durée FLAC dans `LocalAudioPlayer`, comparateur Multiples 3+ pistes responsive (`960px` 2 col. / `1280px` 3 col.), nettoyage du badge version FFmpeg macOS (`v9.1`) et synchronisation du thème de la barre de titre macOS.

### Qualité
- **88 tests unitaires Rust**, `cargo clippy --all-targets -- -D warnings`, `npx tsc --noEmit` et `npm run build` validés à **0 erreur, 0 warning**.

---

## [0.4.1] — 2026-11-29

### Ajouté & Amélioré
- **Détection des mises à jour & gestion fine `Composants essentiels`** :
  - Commande `check_dependency_updates` (timeout 4 s, fallback silencieux hors-ligne) comparant les versions locales (`managed` / `system`) aux dernières releases officielles (`yt-dlp/yt-dlp`, Gyan.dev Windows, Martin Riedl macOS), avec états **`Installer`**, **`Mettre à jour · v…`**, **`À jour`** et bouton **`Vérifier`** dans **Paramètres → Composants essentiels**.
  - Commande `remove_managed_dependency` permettant de supprimer proprement les binaires gérés dans `app_data_dir()/bin/` pour revenir sur les binaires système si présents.
- **Harmonisation `Doublons` / `Multiples`** :
  - Filtre dynamique **`Doublons (N)`** / **`Multiples (N)`** dans la file Bibliothèque dès qu'un groupe contient 3 pistes ou plus, et onglet latéral unifié en **`Multiples A/B`**.

### Sécurité & CI
- **Mise à jour sécurité `zip` → `9.9.0`** : migration vers `zip 9` et gestion propre de `entry.name()` dans `src-tauri/src/deps/mod.rs` (résout l'alerte Dependabot #45).
- **CI Windows (`windows-latest`)** : ajout de `windows-latest` dans `.github/workflows/ci.yml` (`cargo clippy --all-targets -- -D warnings` + `cargo test`, **4/4 jobs CI**).
- **74 tests unitaires Rust** validés à **0 erreur, 0 warning**.

---

## [0.4.0] — 2026-11-29

### Ajouté
- **Gestionnaire intégré `Composants essentiels` (`FFmpeg` / `ffprobe` & `yt-dlp`)** :
  - Installation et mise à jour en 1 clic directement depuis **Paramètres → Composants essentiels** (2 lignes sobres avec sous-titres, badges `Intégré · v…` / `Système · v…` / `Absent` et barres de progression temps réel `deps://progress`), tout en gardant les installeurs légers (~3–4 Mo).
  - **Modale de bienvenue non bloquante** au premier lancement (`Bienvenue dans Tagmaster DJ`) lorsqu'au moins un composant est absent, avec bouton **`Tout installer`** (parallèle, anti double-clic, fermeture automatique + toast) et **`Plus tard`** persisté dans `localStorage`.
  - Bouton **`Installer automatiquement`** ajouté dans la bannière de dépendance à côté de la commande manuelle (`brew` / `winget` / `apt`).
  - **Sécurité & intégrité SHA-256** : stockage isolé dans `app_data_dir()/bin/` avec priorité stricte `managed > system`, vérification SHA-256 obligatoire avant remplacement atomique (`yt-dlp/yt-dlp` `SHA2-256SUMS`, Gyan.dev Windows x64, Martin Riedl macOS arm64/amd64 avec résolution de redirection versionnée + `.sha256` et `chmod 0o755`), extraction ciblée (`ffmpeg` + `ffprobe`) et purge systématique des archives temporaires.

### Corrigé (Windows)
- **Zéro flash de fenêtre CMD (`CREATE_NO_WINDOW`)** : module centralisé `process_util` appliquant `0x0800_0000` sur 100 % des sous-processus `std::process::Command` et `tokio::process::Command` (`ffmpeg`, `yt-dlp`, `explorer`), sans aucun impact macOS/Linux.
- **Vraie transparence Liquid Glass sous Windows (DWM Acrylic & Mica)** : commande `sync_window_appearance` synchronisant dynamiquement le thème natif DWM (`Dark`/`Light`) et le matériau (`Effect::Acrylic` en mode **Translucide**, `Effect::MicaDark`/`MicaLight` en mode **Teinté**) avec calibration CSS scopée `html[data-platform="windows"]` (rendu macOS strictement intact).
- **Fiabilisation de l'Explorateur Windows** : normalisation des chemins (`\\?\` et `\\?\UNC\` retirés, `/` → `\`) et lancement non-bloquant via `raw_arg("/select,\"...\"")` dans `reveal_in_file_manager` et `open_export_directory` (espaces et accents pleinement supportés).

### Qualité & Sécurité
- **72 tests unitaires Rust** couvrant également la priorité `managed > system`, la vérification SHA-256 valide/invalide, la résolution de redirection + `.sha256` Martin Riedl macOS, le parsing des versions `ffmpeg`/`yt-dlp`, l'extraction ZIP ciblée et la normalisation des chemins Explorateur Windows.
- User-Agents HTTP unifiés sur `env!("CARGO_PKG_VERSION")`.
- `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npx tsc --noEmit` et `npm run build` validés à **0 erreur, 0 warning**.

---

## [0.3.0] — 2026-11-28

### Ajouté
- **Packaging natif macOS / Windows & CI/CD GitHub Actions** :
  - Configuration Tauri 2.0 complète pour la génération d'installeurs natifs **macOS (`.dmg`, `.app`)** et **Windows (`.exe` NSIS, `.msi`)**.
  - Workflows `.github/workflows/ci.yml` (validation Rust macOS/Ubuntu + TypeScript/Vite sur chaque PR) et `.github/workflows/release.yml` (publication automatique des builds multi-plateformes sur chaque tag `v*`).
  - Diagnostic intégré au démarrage des dépendances externes **`ffmpeg`** et **`yt-dlp`** (bannière discrète avec commande d'installation adaptée à l'OS : `brew` / `winget` / `apt`).
- **Parallélisme maîtrisé & performances gros lots (3 000+ pistes)** :
  - Identification en parallèle via pool asynchrone borné à **3 workers simultanés** (clients HTTP réutilisés via `OnceLock`, rate-limiters indépendants par source, modale de résilience réseau intacte).
  - Export parallèle (FFmpeg + Table Rase) adapté aux cœurs logiques (`clamp(threads / 2, 2, 4)`), écritures `cache.json` sérialisées et regroupées hors thread principal, lignes de file mémoïsées (`React.memo`).
- **Pochettes locales dès l'import & purge disque automatique** :
  - Extraction asynchrone en arrière-plan des pochettes embarquées dans `tagmaster-dj-thumbs` (affichage immédiat cadré en `object-cover`, remplacé automatiquement par la pochette HD après identification).
  - Nettoyage automatique des miniatures orphelines au démarrage et purge immédiate sur **Vider**, **Nouvelle session** ou suppression de piste.
- **Révélation des exports dans le Finder / Explorateur** :
  - Badge **`Exporté`** cliquable dans la bibliothèque (`open -R` sur macOS, `explorer /select,` sur Windows, `xdg-open` sur Linux) et bouton compact **`Voir`** dans le toast de fin d'export.
- **Dossier d'export personnalisable** :
  - Sélection d'un dossier cible personnalisé (disque externe, clé USB, `MUSIC/` PSP…) dans **Paramètres → Type d'export** avec bouton **Par défaut**, validation préalable en écriture et raccourci dynamique dans la **Sidebar**.
- **Support du tag BPM (`TBPM` / `tmpo` / `BPM`)** :
  - Extraction sans surcoût réseau depuis l'API Deezer et conservation du BPM existant des fichiers sources.
  - Écriture standard **`TBPM`** (ID3v2.3/2.4 sur MP3), atome entier signé **`tmpo`** (`DataType::BeSignedInteger` sur MP4/M4A) et **`BPM`** (Vorbis/FLAC), plus champ discret **BPM** dans le formulaire d'édition de la File de révision.

### Qualité & Sécurité
- **66 tests unitaires Rust** couvrant également la concurrence bornée, la purge sécurisée du cache de miniatures, la validation du dossier d'export, `reveal_in_file_manager` (caractères spéciaux) et l'écriture/relecture BPM sur MP3 et M4A.
- `cargo clippy --all-targets -- -D warnings`, `cargo test`, `tsc --noEmit` et `npm run build` validés à **0 erreur, 0 warning**.

---

## [0.2.0] — 2026-11-27

### Ajouté
- **File de révision interactive & éditeur libre** :
  - Édition de n'importe quelle piste de la bibliothèque (y compris `Identifié` et `Exporté`), lecteur audio local intégré et mode focus pleine largeur sans sidebar.
  - Sélecteur de **16 pochettes HD en ligne** (Apple Music), import d'image locale et saisie d'**URL d'image directe** (JPG, PNG, WebP) avec validation.
- **Support multi-sources & sélecteur unifié à 7 options** :
  - Nouveaux clients backend **Deezer** (API publique, `cover_xl` `1000×1000`), **MusicBrainz + Cover Art Archive** (rate-limit 1 req/s) et **Discogs** (optionnel via `DISCOGS_TOKEN` dans `.env`).
  - Fallback **`yt-dlp`** (YouTube & SoundCloud) prioritaire sur les versions protégées (`Live`, `Remix`, `Mashup`, `Sped Up`, `Slowed`, `Reverb`, `Nightcore`, `Chopped`, `Acoustic`, `Instrumental`) avec séparation explicite `YouTube` / `SoundCloud` en recherche rapide.
  - Cascade `Auto` intelligente : Apple Music (`US → GB → FR`) → Deezer → MusicBrainz → Discogs → YouTube / SoundCloud.
  - Cache mémoire `(storefront, artiste)` sur les lookups `artistId` Apple Music.
- **Paroles synchronisées temps réel & Genius API** :
  - Récupération automatique des paroles synchronisées **LRCLIB** (sans clé) + fallback **Genius API** (`GENIUS_API_KEY` dans `.env`, ignoré sur `Instrumental`).
  - Écriture ID3v2 **`SYLT` + `USLT`** (en conservant la pochette `APIC`) et génération du fichier compagnon **`.lrc`**.
- **Persistance `cache.json` & résilience réseau** :
  - Sauvegarde atomique de l'état de la file et reprise de session au redémarrage (**Reprendre la session précédente** / **Nouvelle session**).
  - Interception automatique des coupures réseau et erreurs HTTP `429`/`5xx` avec modale à 3 choix (**Réessayer**, **Exporter les pistes prêtes**, **Quitter (sauvegardé)**).
- **Détection de doublons & Comparateur audio A/B** :
  - Détection automatique par couple `Artiste + Titre` normalisé et variantes de copies (`__2`, `_1`, `(1)`), badges `Doublon` / `Triplé` / `Quadruplé`.
  - Vue focus A/B côte à côte avec arrêt mutuel automatique des lecteurs audio, comparaison technique (format, bitrate/fréquence, taille, dossier) et 4 actions (**Garder A**, **Garder B**, **Garder les deux**, **Supprimer les deux**).
- **Moteur `FFmpeg` & profils d'export matériels** :
  - Modes audio **`Original`** (Passthrough) et **`MP3 320k`** (`libmp3lame`, CBR 320 kbps, `44,1 kHz`, stéréo).
  - Redimensionnement carré des pochettes en **JPEG baseline** (`SOF0`, anti-progressif / anti-WebP).
  - 3 profils matériels avec icônes SVG sur mesure : **`Standard`** (`1000×1000`, `SYLT`/`.lrc`, UTF-8), **`iPod`** (`600×600` JPEG baseline, FAT32, ID3v2.3) et **`PSP`** (`MP3 320k`, `400×400` JPEG baseline, ASCII strict, ID3v2.3 sans `.lrc`).
- **Interface Liquid Glass macOS & finitions UX** :
  - Transparence macOS native (`Translucide` / `Teinté`) en Mode Clair et Mode Sombre, contrastes WCAG AA+, pastilles coulissantes, menu déroulant compact des formats et popover de profil rapide dans la barre d'export.

### Qualité & Sécurité
- **57 tests unitaires Rust** couvrant toutes les sources, règles métier, sanitizer FAT32/ASCII, `FFmpeg` JPEG baseline, `cache.json` et détection de doublons.
- `cargo clippy --all-targets`, `cargo check`, `tsc --noEmit` et `npm run build` validés à **0 erreur, 0 warning**.
- `.env` et `cache.json` strictement exclus de Git.

---

## [0.1.0] — Sprint 1 (MVP)

### Ajouté
- Socle Tauri 2.0 + React 19 + TypeScript + Tailwind CSS v4 + Rust.
- Scanner récursif audio (`MP3`, `M4A`, `AAC`, `FLAC`, `WAV`) avec détection des mots-clés protégés.
- Identification Apple Music (`US → GB → FR`), règles de tagging strictes (featurings, `Album Artist`, compilations, multi-disques) et nettoyage Table Rase (`lofty`).
- Export non destructif Plat / Dynamique dans `Documents/Tagmaster_DJ_Export` avec garde de longueur Windows (248 car.).
