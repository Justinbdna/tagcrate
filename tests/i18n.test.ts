import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  DEFAULT_LANGUAGE,
  LANGUAGE_STORAGE_KEY,
  createI18nStore,
  en,
  fr,
  getLocale,
  getPluralCategory,
  interpolate,
  localizeBackendMessage,
  loadLanguage,
  normalizeLanguage,
  saveLanguage,
  translate,
  translatePlural,
  type KeyValueStorage,
  type Language,
  type TranslationKey,
} from "../src/i18n/index.ts";

class MemoryStorage implements KeyValueStorage {
  private map = new Map<string, string>();
  getItem(key: string): string | null {
    return this.map.has(key) ? (this.map.get(key) ?? null) : null;
  }
  setItem(key: string, value: string): void {
    this.map.set(key, value);
  }
}

function extractPlaceholders(template: string): string[] {
  const matches = [...template.matchAll(/\{([a-zA-Z0-9_]+)\}/g)].map(
    (m) => m[1],
  );
  return [...new Set(matches)].sort();
}

describe("i18n dictionaries parity", () => {
  const frKeys = Object.keys(fr).sort() as TranslationKey[];
  const enKeys = Object.keys(en).sort() as TranslationKey[];

  it("maintains strict 100% key parity between fr.ts and en.ts", () => {
    const missingInEn = frKeys.filter((k) => !(k in en));
    const extraInEn = enKeys.filter((k) => !(k in fr));

    assert.deepEqual(
      missingInEn,
      [],
      `Clés manquantes dans en.ts: ${missingInEn.join(", ")}`,
    );
    assert.deepEqual(
      extraInEn,
      [],
      `Clés en trop dans en.ts: ${extraInEn.join(", ")}`,
    );
    assert.equal(frKeys.length, enKeys.length);
    assert.ok(frKeys.length >= 250, `Expected >= 250 keys, got ${frKeys.length}`);
  });

  it("contains no empty or whitespace-only values in either language", () => {
    for (const key of frKeys) {
      assert.equal(typeof fr[key], "string", `fr[${key}] must be string`);
      assert.equal(typeof en[key], "string", `en[${key}] must be string`);
      assert.ok(fr[key].trim().length > 0, `fr[${key}] must not be empty`);
      assert.ok(en[key].trim().length > 0, `en[${key}] must not be empty`);
    }
  });

  it("matches exact interpolation placeholders {param} on every key", () => {
    for (const key of frKeys) {
      const frPlaceholders = extractPlaceholders(fr[key]);
      const enPlaceholders = extractPlaceholders(en[key]);
      assert.deepEqual(
        enPlaceholders,
        frPlaceholders,
        `Placeholder mismatch on key "${key}": fr=${JSON.stringify(frPlaceholders)} vs en=${JSON.stringify(enPlaceholders)}`,
      );
    }
  });
});

describe("i18n runtime, persistence, interpolation & plurals", () => {
  it("normalizes unknown/invalid values to default French ('fr')", () => {
    assert.equal(DEFAULT_LANGUAGE, "fr");
    assert.equal(normalizeLanguage(undefined), "fr");
    assert.equal(normalizeLanguage(null), "fr");
    assert.equal(normalizeLanguage(""), "fr");
    assert.equal(normalizeLanguage("fr"), "fr");
    assert.equal(normalizeLanguage("fr-FR"), "fr");
    assert.equal(normalizeLanguage("de"), "fr");
    assert.equal(normalizeLanguage("en"), "en");
    assert.equal(normalizeLanguage("EN"), "en");
    assert.equal(normalizeLanguage("en-US"), "en");
  });

  it("persists and reloads tagcrate_language cleanly with safe fallbacks", () => {
    const storage = new MemoryStorage();
    assert.equal(LANGUAGE_STORAGE_KEY, "tagcrate_language");
    assert.equal(loadLanguage(storage), "fr");

    saveLanguage("en", storage);
    assert.equal(storage.getItem(LANGUAGE_STORAGE_KEY), "en");
    assert.equal(loadLanguage(storage), "en");

    saveLanguage("fr", storage);
    assert.equal(loadLanguage(storage), "fr");

    storage.setItem(LANGUAGE_STORAGE_KEY, "corrupted_value");
    assert.equal(loadLanguage(storage), "fr");
  });

  it("switches live fr <-> en, notifies listeners and triggers document lang hook", () => {
    const storage = new MemoryStorage();
    const syncedLangs: Language[] = [];
    const store = createI18nStore(storage, (lang) => syncedLangs.push(lang));
    const observed: Language[] = [];

    const unsubscribe = store.subscribe(() => {
      observed.push(store.getSnapshot());
    });

    assert.equal(store.getSnapshot(), "fr");
    assert.deepEqual(syncedLangs, ["fr"]);

    // No-op when setting same language
    store.setLanguage("fr");
    assert.equal(observed.length, 0);

    store.setLanguage("en");
    assert.equal(store.getSnapshot(), "en");
    assert.equal(loadLanguage(storage), "en");
    assert.equal(getLocale(store.getSnapshot()), "en-US");

    store.setLanguage("fr");
    assert.equal(store.getSnapshot(), "fr");
    assert.equal(loadLanguage(storage), "fr");
    assert.equal(getLocale(store.getSnapshot()), "fr-FR");

    unsubscribe();
    assert.deepEqual(observed, ["en", "fr"]);
    assert.deepEqual(syncedLangs, ["fr", "en", "fr"]);
  });

  it("interpolates placeholders and preserves missing params safely", () => {
    assert.equal(
      interpolate("Export {mode} · {count} pistes", { mode: "Plat", count: 4 }),
      "Export Plat · 4 pistes",
    );
    assert.equal(interpolate("Bonjour {name}", {}), "Bonjour {name}");
    assert.equal(
      translate("fr", "common.exportModeLabel", { mode: "Dynamique" }),
      "Export Dynamique",
    );
    assert.equal(
      translate("en", "common.exportModeLabel", { mode: "Dynamic" }),
      "Dynamic Export",
    );
  });

  it("handles FR (0 & 1 singular) vs EN (only 1 singular) plural rules accurately", () => {
    assert.equal(getPluralCategory(0, "fr"), "one");
    assert.equal(getPluralCategory(1, "fr"), "one");
    assert.equal(getPluralCategory(2, "fr"), "other");

    assert.equal(getPluralCategory(0, "en"), "other");
    assert.equal(getPluralCategory(1, "en"), "one");
    assert.equal(getPluralCategory(2, "en"), "other");

    assert.equal(
      translatePlural("fr", "common.trackCount.one", "common.trackCount.other", 0),
      "0 piste",
    );
    assert.equal(
      translatePlural("fr", "common.trackCount.one", "common.trackCount.other", 1),
      "1 piste",
    );
    assert.equal(
      translatePlural("fr", "common.trackCount.one", "common.trackCount.other", 5),
      "5 pistes",
    );

    assert.equal(
      translatePlural("en", "common.trackCount.one", "common.trackCount.other", 0),
      "0 tracks",
    );
    assert.equal(
      translatePlural("en", "common.trackCount.one", "common.trackCount.other", 1),
      "1 track",
    );
    assert.equal(
      translatePlural("en", "common.trackCount.one", "common.trackCount.other", 5),
      "5 tracks",
    );
  });
});

describe("backend message localization", () => {
  it("keeps French untouched and translates known Rust messages in English", () => {
    const fr1 = "Suggestions disponibles";
    assert.equal(localizeBackendMessage(fr1, "fr"), fr1);
    assert.equal(localizeBackendMessage(fr1, "en"), "Suggestions available");
    assert.equal(
      localizeBackendMessage("Version protégée (« remix ») · À réviser", "en"),
      "Protected version (“remix”) · Needs review",
    );
    assert.equal(
      localizeBackendMessage("Téléchargement de FFmpeg (42%)…", "en"),
      "Downloading FFmpeg (42%)…",
    );
    assert.equal(
      localizeBackendMessage(
        "Limite de requêtes atteinte (HTTP 429). Réessayez dans quelques instants.",
        "en",
      ),
      "Rate limit reached (HTTP 429). Try again in a moment.",
    );
    assert.equal(localizeBackendMessage("Message inconnu", "en"), "Message inconnu");
    assert.equal(localizeBackendMessage(null, "en"), "");
  });

  it("formats the AI connection banner with FR/EN plurals", () => {
    assert.equal(
      translatePlural("fr", "aiCard.connectedBanner.one", "aiCard.connectedBanner.other", 4, { ms: 13 }),
      "Connecté · 4 modèles détectés (13 ms)",
    );
    assert.equal(
      translatePlural("en", "aiCard.connectedBanner.one", "aiCard.connectedBanner.other", 4, { ms: 13 }),
      "Connected · 4 models detected (13 ms)",
    );
    assert.equal(
      translatePlural("en", "aiCard.connectedBanner.one", "aiCard.connectedBanner.other", 1, { ms: 8 }),
      "Connected · 1 model detected (8 ms)",
    );
  });

  it("renders the resumed-session notice in both languages from structured counts", () => {
    const build = (lang: Language) =>
      translate(lang, "library.sessionResumedNotice", {
        exported: translatePlural(lang, "library.alreadyProcessed.one", "library.alreadyProcessed.other", 0),
        remaining: translatePlural(lang, "library.remainingCount.one", "library.remainingCount.other", 5),
      });
    assert.equal(build("fr"), "Session reprise — 0 piste déjà traitée · 5 restantes");
    assert.match(build("en"), /^Session resumed — 0 tracks already processed · 5 remaining$/);
  });
});
