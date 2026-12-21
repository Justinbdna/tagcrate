import { useCallback, useEffect, useRef, useSyncExternalStore } from "react";
import {
  getLocale,
  i18nStore,
  translate,
  translatePlural,
  type Language,
  type TranslationKey,
  type TranslationParams,
} from "../i18n";

export interface UseI18nResult {
  language: Language;
  locale: string;
  setLanguage: (language: Language) => void;
  t: (key: TranslationKey, params?: TranslationParams) => string;
  tp: (
    oneKey: TranslationKey,
    otherKey: TranslationKey,
    count: number,
    params?: TranslationParams,
  ) => string;
}

/**
 * Hook global synchronisé pour la langue de l'interface (`fr` / `en`).
 * Permet une bascule instantanée de toute l'application sans rechargement.
 */
export function useI18n(): UseI18nResult {
  const language = useSyncExternalStore(
    i18nStore.subscribe,
    i18nStore.getSnapshot,
    i18nStore.getSnapshot,
  );

  const setLanguage = useCallback((next: Language) => {
    i18nStore.setLanguage(next);
  }, []);

  const t = useCallback(
    (key: TranslationKey, params?: TranslationParams) =>
      translate(language, key, params),
    [language],
  );

  const tp = useCallback(
    (
      oneKey: TranslationKey,
      otherKey: TranslationKey,
      count: number,
      params?: TranslationParams,
    ) => translatePlural(language, oneKey, otherKey, count, params),
    [language],
  );

  return {
    language,
    locale: getLocale(language),
    setLanguage,
    t,
    tp,
  };
}

/**
 * Exécute `callback` à chaque changement de langue (jamais au montage).
 * Sert à purger les bannières d'erreur transitoires déjà formatées dans l'ancienne langue.
 */
export function useOnLanguageChange(callback: () => void): void {
  const language = useSyncExternalStore(
    i18nStore.subscribe,
    i18nStore.getSnapshot,
    i18nStore.getSnapshot,
  );
  const previous = useRef(language);
  const latest = useRef(callback);
  latest.current = callback;

  useEffect(() => {
    if (previous.current !== language) {
      previous.current = language;
      latest.current();
    }
  }, [language]);
}
