import { useEffect, useState } from "react";
import { syncWindowAppearance } from "../services/tauriBridge";
import type { ThemeMode } from "../types/track";

const THEME_STORAGE_KEY = "tagcrate_theme";

export function useTheme() {
  const [theme, setTheme] = useState<ThemeMode>(() => {
    const saved = window.localStorage.getItem(THEME_STORAGE_KEY);
    return saved === "light" ? "light" : "dark";
  });

  useEffect(() => {
    const root = document.documentElement;
    root.classList.remove("dark", "light");
    root.classList.add(theme);
    window.localStorage.setItem(THEME_STORAGE_KEY, theme);
  }, [theme]);

  useEffect(() => {
    let active = true;
    void syncWindowAppearance(theme, "tinted")
      .then((platform) => {
        if (active && platform) {
          document.documentElement.dataset.platform = platform;
        }
      })
      .catch(() => {
        // Ignore en mode aperçu navigateur
      });
    return () => {
      active = false;
    };
  }, [theme]);

  const toggleTheme = () => {
    setTheme((prev) => (prev === "dark" ? "light" : "dark"));
  };

  return {
    theme,
    setTheme,
    toggleTheme,
  };
}
