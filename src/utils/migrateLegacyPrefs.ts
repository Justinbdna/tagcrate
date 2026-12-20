/**
 * Migration non destructive des préférences locales de Tagmaster DJ vers TagCrate.
 *
 * - Ne supprime jamais les anciennes clés (repli sûr si l'utilisateur ouvre l'ancienne version).
 * - N'écrase jamais une préférence déjà enregistrée sous TagCrate.
 */

const LEGACY_TO_CURRENT_KEYS: ReadonlyArray<readonly [string, string]> = [
  ["tagmaster_dj_theme", "tagcrate_theme"],
  ["tagmaster_dj_glass_tint", "tagcrate_glass_tint"],
  ["tagmaster_dj_format_mode", "tagcrate_format_mode"],
  ["tagmaster_dj_hardware_profile", "tagcrate_hardware_profile"],
  ["tagmaster_dj_normalization_mode", "tagcrate_normalization_mode"],
  ["tagmaster_dj_key_format", "tagcrate_key_format"],
  ["tagmaster_dj_export_dir", "tagcrate_export_dir"],
  ["TagCrate_Export_dir", "tagcrate_export_dir"],
  ["tagmaster_dj_welcome_deps_dismissed", "tagcrate_welcome_deps_dismissed"],
  ["tagmaster_dj_session_cache_v1", "tagcrate_session_cache_v1"],
];

let migrated = false;

export function migrateLegacyPreferences(): void {
  if (migrated || typeof window === "undefined") return;
  migrated = true;

  try {
    const storage = window.localStorage;
    for (const [legacyKey, currentKey] of LEGACY_TO_CURRENT_KEYS) {
      if (storage.getItem(currentKey) !== null) continue;
      const legacyValue = storage.getItem(legacyKey);
      if (legacyValue !== null && legacyValue.trim().length > 0) {
        storage.setItem(currentKey, legacyValue);
      }
    }
  } catch {
    // Non-bloquant si localStorage est indisponible ou restreint
  }
}
