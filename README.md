<div align="center">
  <img src="src-tauri/icons/128x128@2x.png" alt="Tagmaster DJ" width="88" height="88" />
  <h1>Tagmaster DJ</h1>
  <p><strong>Tagger musical desktop 100 % open-source &amp; local-first (macOS &amp; Windows)</strong><br />Nettoyez, identifiez, enrichissez (pochettes HD, paroles synchronisées, BPM), dédoublonnez et exportez vos bibliothèques locales pour Mac, Windows, iPod, PSP et Jellyfin/Navidrome.</p>

  <p>
    <a href="https://github.com/Justinbdna/tagmaster-dj/releases/latest"><img src="https://img.shields.io/github/v/release/Justinbdna/tagmaster-dj?label=Release&color=blue" alt="Latest Release" /></a>
    <a href="https://github.com/Justinbdna/tagmaster-dj/actions/workflows/ci.yml"><img src="https://github.com/Justinbdna/tagmaster-dj/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
    <a href="LICENSE"><img src="https://img.shields.io/github/license/Justinbdna/tagmaster-dj?color=yellow" alt="License: MIT" /></a>
    <a href="https://github.com/Justinbdna/tagmaster-dj/releases/latest"><img src="https://img.shields.io/badge/macOS%20%2F%20Windows-Tauri%202.0-black" alt="macOS / Windows" /></a>
  </p>

  <p>
    <strong>⬇️ <a href="https://github.com/Justinbdna/tagmaster-dj/releases/latest">Télécharger la v0.4.1</a></strong> ·
    <strong>🇫🇷 <a href="https://github.com/Justinbdna/tagmaster-dj/discussions/27">FAQ Français</a></strong> ·
    <strong>🇬🇧 <a href="https://github.com/Justinbdna/tagmaster-dj/discussions/28">FAQ English</a></strong> ·
    <strong>💡 <a href="https://github.com/Justinbdna/tagmaster-dj/discussions/categories/ideas">Ideas</a></strong>
  </p>
</div>

---

## Aperçu — Interface Liquid Glass (Sombre & Clair)

| Mode Sombre | Mode Clair |
| :---: | :---: |
| ![Tagmaster DJ — Mode Sombre](docs/assets/preview-dark.png) | ![Tagmaster DJ — Mode Clair](docs/assets/preview-light.png) |

---

## ⬇️ Téléchargement (`v0.4.1`)

👉 **[Télécharger la dernière version (`v0.4.1`) sur GitHub Releases](https://github.com/Justinbdna/tagmaster-dj/releases/latest)**

| Plateforme | Installeur | Taille |
| :--- | :--- | :---: |
| **macOS (Apple Silicon)** | `Tagmaster.DJ_0.4.1_aarch64.dmg` | ~4,4 Mo |
| **Windows (`x64` NSIS)** | `Tagmaster.DJ_0.4.1_x64-setup.exe` | ~2,9 Mo |
| **Windows (`x64` MSI FR)** | `Tagmaster.DJ_0.4.1_x64_fr-FR.msi` | ~4,1 Mo |

<details>
<summary>🔒 <strong>Première ouverture : macOS Gatekeeper (« est endommagé ») &amp; Windows SmartScreen</strong></summary>

Tagmaster DJ est **100 % open-source (MIT)** et compilé publiquement via [GitHub Actions](.github/workflows/release.yml), sans certificat payant Apple Developer / EV Code Signing.

* **macOS (Apple Silicon) :** si macOS affiche *« Tagmaster DJ est endommagé et ne peut pas être ouvert »*, l'app n'est pas corrompue — c'est uniquement l'attribut de quarantaine navigateur (`com.apple.quarantine`) sur une app non notarisée. Copiez l'app dans `/Applications` puis exécutez une seule fois dans le Terminal :
  ```bash
  xattr -cr "/Applications/Tagmaster DJ.app"
  ```
* **Windows :** sur la fenêtre SmartScreen, cliquez sur **Informations complémentaires** → **Exécuter quand même**.

</details>

---

## ✨ Profils matériels & points forts

| Profil | Audio | Pochette | Tags & compatibilité |
| :--- | :--- | :--- | :--- |
| **`Standard`** | Original *(ou MP3 320k)* | HD jusqu'à `1000×1000` | UTF-8, ID3v2.4, **`SYLT` + `USLT` + `.lrc`**, **`TBPM` / `tmpo` / `BPM`** |
| **`iPod`** | MP3/M4A conservés *(FLAC/WAV → MP3 320k)* | JPEG baseline `600×600` | Sanitizer **FAT32** *(sans emojis)*, ID3v2.3, `USLT`, `TBPM` / `tmpo` |
| **`PSP`** | Conversion **MP3 CBR 320 kbps** (`44,1 kHz`) | JPEG baseline `400×400` | Sanitizer **ASCII strict** *(Memory Stick Pro Duo / XMB)*, ID3v2.3 sans `.lrc` |

* **Interface Liquid Glass Clair & Sombre (macOS & Windows) :** translucidité native macOS (`Translucide` / `Teinté`) et Windows 10/11 (DWM **Acrylic** en mode Translucide, **Mica** en mode Teinté), zéro flash CMD (`CREATE_NO_WINDOW`), pochettes locales affichées dès l'import (cache `tagmaster-dj-thumbs` purgé automatiquement) et mode focus.
* **7 sources d'identification (`Auto` ou manuel) :** Apple Music (`US → GB → FR`), Deezer, MusicBrainz + Cover Art Archive, Discogs *(optionnel)*, YouTube & SoundCloud (`yt-dlp`) — avec protection stricte des versions *Live, Remix, Mashup, Sped Up, Acoustic, Instrumental*.
* **Paroles synchronisées & BPM :** récupération automatique **LRCLIB** *(sans clé)* + fallback **Genius** *(optionnel)* → écriture **`SYLT` / `USLT` / `.lrc`**, et tag **BPM** standard (**`TBPM`** MP3, atome entier signé **`tmpo`** M4A, **`BPM`** FLAC) éditable en File de révision.
* **Comparateur Multiples A/B & résilience :** arbitrage audio côte à côte (`Doublon`, `Triplé`, `Quadruplé`…) avec arrêt mutuel, sauvegarde atomique `cache.json` et reprise de session après coupure réseau.
* **Rapide & non destructif :** identification parallèle (×3), export multi-threadé (`clamp(threads / 2, 2, 4)`), dossier d'export personnalisable (disque externe, clé USB, `MUSIC/` PSP) et badge **`Exporté`** cliquable vers le Finder / Explorateur.

---

## 🛠️ Composants essentiels (`FFmpeg` & `yt-dlp`) — installation intégrée en 1 clic

Tagmaster DJ garde un installeur léger (~3–4 Mo) et fonctionne **dès l'installation** pour le scan, l'identification (Apple Music, Deezer, MusicBrainz, Discogs), les paroles, les doublons A/B, le BPM et l'export **Original (Passthrough)**.

Pour activer le transcodage **MP3 320k**, les pochettes JPEG baseline (**iPod / PSP**) et la recherche étendue **YouTube / SoundCloud**, vous pouvez installer et mettre à jour **`FFmpeg`** et **`yt-dlp`** directement depuis l'application :
* **Modale de bienvenue** non bloquante au premier lancement (**`Tout installer`** en 1 clic ou **`Plus tard`**).
* **Paramètres → Composants essentiels :** gestion individuelle (`Installer` / `Mettre à jour` / `À jour`), détection silencieuse des mises à jour, suppression propre vers le système et **vérification SHA-256 stricte** (extraction `zip 9.9.0`, binaires isolés dans `app_data_dir()/bin/`, priorité automatique `Intégré > Système`).

Si vous préférez gérer ces outils via votre gestionnaire de paquets système, Tagmaster DJ les détecte automatiquement :

```bash
# macOS (Homebrew)
brew install ffmpeg yt-dlp

# Windows (WinGet)
winget install Gyan.FFmpeg yt-dlp.yt-dlp
```

---

## 💻 Développement local

Prérequis : **Node.js 20+**, **Rust (`cargo`)** et (Windows) *Microsoft C++ Build Tools* + *WebView2*.

```bash
npm install
npm run tauri dev
```

```bash
# Tests unitaires Rust (74 tests) & validation stricte
cd src-tauri && cargo clippy --all-targets -- -D warnings && cargo test
```

---

## 📚 Liens rapides & conformité

* 📋 **[CHANGELOG.md](CHANGELOG.md)** — Historique détaillé des versions
* ⚖️ **[LICENSE](LICENSE)** & **[NOTICE](NOTICE)** — Licence MIT pure et mentions des outils/services tiers non redistribués
* 🔐 **[SECURITY.md](SECURITY.md)** — Politique de sécurité et modèle 100 % local sans télémétrie
* 💬 **GitHub Discussions :** [Annonce `v0.3.0`](https://github.com/Justinbdna/tagmaster-dj/discussions/29) · [🇫🇷 FAQ Français](https://github.com/Justinbdna/tagmaster-dj/discussions/27) · [🇬🇧 FAQ English](https://github.com/Justinbdna/tagmaster-dj/discussions/28) · [💡 Ideas](https://github.com/Justinbdna/tagmaster-dj/discussions/categories/ideas)
