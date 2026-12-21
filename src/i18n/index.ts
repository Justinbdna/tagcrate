import { en } from "./en.ts";
import { fr, type TranslationDictionary, type TranslationKey } from "./fr.ts";

export type Language = "fr" | "en";
export type TranslationParams = Record<string, string | number>;

export interface KeyValueStorage {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

export const LANGUAGE_STORAGE_KEY = "tagcrate_language";
export const DEFAULT_LANGUAGE: Language = "fr";
export const SUPPORTED_LANGUAGES: readonly Language[] = ["fr", "en"] as const;

export const DICTIONARIES: Readonly<Record<Language, TranslationDictionary>> = {
  fr,
  en,
};

export type { TranslationDictionary, TranslationKey };
export { localizeBackendMessage } from "./backendMessages.ts";
export { fr, en };

const PLURAL_RULES: Readonly<Record<Language, Intl.PluralRules>> = {
  fr: new Intl.PluralRules("fr-FR"),
  en: new Intl.PluralRules("en-US"),
};

/**
 * Normalise une valeur quelconque en langue supportée (`"fr"` par défaut).
 */
export function normalizeLanguage(raw: unknown): Language {
  if (typeof raw !== "string") return DEFAULT_LANGUAGE;
  const cleaned = raw.trim().toLowerCase();
  if (cleaned === "en" || cleaned.startsWith("en-")) return "en";
  return DEFAULT_LANGUAGE;
}

/** Retourne la locale BCP 47 associée à la langue active. */
export function getLocale(language: Language = getLanguage()): string {
  return language === "en" ? "en-US" : "fr-FR";
}

/** Lit la langue persistée depuis un storage donné (défaut `"fr"`). */
export function loadLanguage(storage?: KeyValueStorage | null): Language {
  if (!storage) return DEFAULT_LANGUAGE;
  try {
    const raw = storage.getItem(LANGUAGE_STORAGE_KEY);
    if (!raw) return DEFAULT_LANGUAGE;
    return normalizeLanguage(raw);
  } catch {
    return DEFAULT_LANGUAGE;
  }
}

/** Persiste la langue active dans un storage donné (tolère les erreurs de quota). */
export function saveLanguage(
  language: Language,
  storage?: KeyValueStorage | null,
): void {
  if (!storage) return;
  try {
    storage.setItem(LANGUAGE_STORAGE_KEY, normalizeLanguage(language));
  } catch {
    // Ignore storage quota / private mode errors
  }
}

/** Synchronise l'attribut `<html lang="...">` lorsque le DOM est disponible. */
export function syncDocumentLanguage(language: Language): void {
  if (typeof document !== "undefined" && document.documentElement) {
    document.documentElement.lang = language;
  }
}

/** Interpole les placeholders `{key}` d'une chaîne traduite. */
export function interpolate(
  template: string,
  params?: TranslationParams,
): string {
  if (!params) return template;
  return template.replace(/\{([a-zA-Z0-9_]+)\}/g, (match, key: string) => {
    const value = params[key];
    return value === undefined ? match : String(value);
  });
}

/** Retourne la catégorie plurielle (`"one"` ou `"other"`) selon la langue active. */
export function getPluralCategory(
  count: number,
  language: Language,
): "one" | "other" {
  const safeCount = Number.isFinite(count) ? Math.abs(count) : 0;
  return PLURAL_RULES[language].select(safeCount) === "one" ? "one" : "other";
}

/** Traduit une clé typée dans une langue donnée avec interpolation optionnelle. */
export function translate(
  language: Language,
  key: TranslationKey,
  params?: TranslationParams,
): string {
  const dict = DICTIONARIES[language] ?? DICTIONARIES[DEFAULT_LANGUAGE];
  const template = dict[key] ?? DICTIONARIES[DEFAULT_LANGUAGE][key];
  return interpolate(template, params);
}

/** Traduit une forme singulier / pluriel selon les règles de la langue donnée. */
export function translatePlural(
  language: Language,
  oneKey: TranslationKey,
  otherKey: TranslationKey,
  count: number,
  params?: TranslationParams,
): string {
  const key = getPluralCategory(count, language) === "one" ? oneKey : otherKey;
  return translate(language, key, { count, ...params });
}

type LanguageListener = () => void;

export interface I18nStore {
  getSnapshot: () => Language;
  subscribe: (listener: LanguageListener) => () => void;
  setLanguage: (language: Language) => void;
  reloadFromStorage: () => void;
}

/**
 * Crée un store réactif synchronisant la langue active à travers toute l'application
 * sans aucun rechargement de page.
 */
export function createI18nStore(
  storage?: KeyValueStorage | null,
  onLanguageChange?: (language: Language) => void,
): I18nStore {
  let state: Language = loadLanguage(storage);
  const listeners = new Set<LanguageListener>();

  onLanguageChange?.(state);

  const emit = () => {
    for (const listener of listeners) {
      listener();
    }
  };

  const commit = (next: Language) => {
    const normalized = normalizeLanguage(next);
    if (normalized === state) return;
    state = normalized;
    saveLanguage(state, storage);
    onLanguageChange?.(state);
    emit();
  };

  return {
    getSnapshot: () => state,
    subscribe: (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    setLanguage: (nextLanguage) => {
      commit(nextLanguage);
    },
    reloadFromStorage: () => {
      const loaded = loadLanguage(storage);
      if (loaded !== state) {
        state = loaded;
        onLanguageChange?.(state);
        emit();
      }
    },
  };
}

function getBrowserLocalStorage(): KeyValueStorage | null {
  try {
    if (typeof window !== "undefined" && window.localStorage) {
      return window.localStorage;
    }
  } catch {
    // Unavailable
  }
  return null;
}

export const i18nStore: I18nStore = createI18nStore(
  getBrowserLocalStorage(),
  syncDocumentLanguage,
);

if (
  typeof window !== "undefined" &&
  typeof window.addEventListener === "function"
) {
  window.addEventListener("storage", (event) => {
    if (event.key === LANGUAGE_STORAGE_KEY) {
      i18nStore.reloadFromStorage();
    }
  });
}

export function getLanguage(): Language {
  return i18nStore.getSnapshot();
}

export function setLanguage(language: Language): void {
  i18nStore.setLanguage(language);
}

export function t(key: TranslationKey, params?: TranslationParams): string {
  return translate(i18nStore.getSnapshot(), key, params);
}

export function tp(
  oneKey: TranslationKey,
  otherKey: TranslationKey,
  count: number,
  params?: TranslationParams,
): string {
  return translatePlural(
    i18nStore.getSnapshot(),
    oneKey,
    otherKey,
    count,
    params,
  );
}
