# Security Policy

## Supported Versions

Only the latest stable release series receives security and stability updates:

| Version | Supported |
| :--- | :--- |
| `v0.4.x` | ✅ Supported |
| `< v0.4.0` | ❌ Unsupported (please update to the [latest release](https://github.com/Justinbdna/tagmaster-dj/releases/latest)) |

## Reporting a Vulnerability

Please **do not** open a public GitHub Issue for security vulnerabilities (e.g., command injection, path traversal in export/reveal routines, or unsafe file handling).

Instead, report vulnerabilities privately via **GitHub Private Vulnerability Reporting**:

1. Open the [**Security** tab](https://github.com/Justinbdna/tagmaster-dj/security) of this repository.
2. Click **Report a vulnerability** (or go directly to [New Security Advisory](https://github.com/Justinbdna/tagmaster-dj/security/advisories/new)).
3. Include the affected version, OS (macOS / Windows), reproduction steps, and any relevant anonymized details.

We aim to acknowledge reports within **72 hours** and coordinate a fix before public disclosure.

## Privacy & Local-First Trust Model

* **100% local & zero telemetry:** Tagmaster DJ runs entirely on your machine. It sends no analytics, crash beacons, or usage telemetry to any third-party server.
* **Non-destructive by design:** Original audio files are never overwritten; all tagged exports are written to `Documents/Tagmaster_DJ_Export` (or your chosen custom export directory).
* **Local-only API keys:** Optional `GENIUS_API_KEY` and `DISCOGS_TOKEN` credentials are stored exclusively in your local `.env` file (excluded from Git via `.gitignore`) and sent directly to their respective APIs only when you trigger a lookup.
* **Open-source & CI-built:** Every macOS (`.dmg`) and Windows (`.exe` / `.msi`) release binary is built transparently from source via [GitHub Actions](.github/workflows/release.yml).
