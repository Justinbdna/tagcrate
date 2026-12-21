import { ArrowLeft, FolderTree, Layers, Moon, Sun } from "lucide-react";
import { useI18n } from "../../hooks/useI18n";
import type { TranslationKey } from "../../i18n";
import type {
  AppView,
  ExportMode,
  GlassTint,
  ThemeMode,
} from "../../types/track";

interface TopBarProps {
  activeView: AppView;
  exportMode: ExportMode;
  onChangeExportMode: (mode: ExportMode) => void;
  theme: ThemeMode;
  onToggleTheme: () => void;
  glassTint: GlassTint;
  onChangeGlassTint: (tint: GlassTint) => void;
  onBackToLibrary?: () => void;
}

const VIEW_TITLE_KEYS: Record<
  AppView,
  { titleKey: TranslationKey; subtitleKey: TranslationKey }
> = {
  library: {
    titleKey: "topbar.library.title",
    subtitleKey: "topbar.library.subtitle",
  },
  playlists: {
    titleKey: "topbar.playlists.title",
    subtitleKey: "topbar.playlists.subtitle",
  },
  review: {
    titleKey: "topbar.review.title",
    subtitleKey: "topbar.review.subtitle",
  },
  duplicates: {
    titleKey: "topbar.duplicates.title",
    subtitleKey: "topbar.duplicates.subtitle",
  },
  settings: {
    titleKey: "topbar.settings.title",
    subtitleKey: "topbar.settings.subtitle",
  },
};

export function TopBar({
  activeView,
  exportMode,
  onChangeExportMode,
  theme,
  onToggleTheme,
  glassTint,
  onChangeGlassTint,
  onBackToLibrary,
}: TopBarProps) {
  const { t } = useI18n();
  const meta = VIEW_TITLE_KEYS[activeView];

  return (
    <header className="liquid-glass flex shrink-0 flex-wrap items-center justify-between gap-2.5 rounded-[22px] px-4 py-3 sm:gap-3 sm:px-5 sm:py-3.5">
      {/* Left: Focus back button (in review or duplicates mode) + Title & subtitle */}
      <div className="relative z-10 flex min-w-0 flex-1 flex-wrap items-center gap-2.5 sm:gap-3.5">
        {(activeView === "review" || activeView === "duplicates") &&
          onBackToLibrary && (
            <button
              type="button"
              onClick={onBackToLibrary}
              className="liquid-glass-pill flex shrink-0 cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3.5 py-1.5 text-[12px] font-medium text-primary"
            >
              <ArrowLeft className="h-3.5 w-3.5 text-sky-400" />
              <span>{t("common.backToLibrary")}</span>
            </button>
          )}

        <div className="min-w-0">
          <h2 className="truncate text-[17px] font-semibold tracking-[-0.02em] text-primary">
            {t(meta.titleKey)}
          </h2>
          <p className="truncate text-[12px] text-secondary">
            {t(meta.subtitleKey)}
          </p>
        </div>
      </div>

      {/* Interactive Liquid Glass Controls */}
      <div className="relative z-10 flex flex-wrap items-center gap-2.5">
        {/* Segmented Control: Dynamic vs Flat Export Mode with smooth sliding pill */}
        <div
          className="liquid-glass-pill relative grid grid-cols-2 items-center rounded-full p-1"
          role="group"
          aria-label={t("topbar.exportModeAria")}
        >
          <span
            aria-hidden="true"
            className="liquid-glass-active pointer-events-none absolute inset-y-1 left-1 w-[calc(50%-4px)] rounded-full transition-transform duration-200 ease-out"
            style={{
              transform:
                exportMode === "flat" ? "translateX(100%)" : "translateX(0%)",
            }}
          />
          <button
            type="button"
            onClick={() => onChangeExportMode("dynamic")}
            title={t("topbar.exportDynamicTitle")}
            className={`relative z-10 flex cursor-pointer items-center justify-center gap-1.5 whitespace-nowrap rounded-full px-3 py-1.5 text-[12px] font-medium transition-colors duration-200 ${
              exportMode === "dynamic"
                ? "text-primary"
                : "text-secondary hover:text-primary"
            }`}
          >
            <FolderTree className="h-3.5 w-3.5" strokeWidth={1.9} />
            <span>{t("common.exportDynamic")}</span>
          </button>

          <button
            type="button"
            onClick={() => onChangeExportMode("flat")}
            title={t("topbar.exportFlatTitle")}
            className={`relative z-10 flex cursor-pointer items-center justify-center gap-1.5 whitespace-nowrap rounded-full px-3 py-1.5 text-[12px] font-medium transition-colors duration-200 ${
              exportMode === "flat"
                ? "text-primary"
                : "text-secondary hover:text-primary"
            }`}
          >
            <Layers className="h-3.5 w-3.5" strokeWidth={1.9} />
            <span>{t("common.exportFlat")}</span>
          </button>
        </div>

        {/* Glass Tint Segmented Control: Translucide vs Teinté */}
        <div
          className="liquid-glass-pill relative grid grid-cols-2 items-center rounded-full p-1"
          role="group"
          aria-label={t("topbar.glassDensityAria")}
        >
          <span
            aria-hidden="true"
            className="liquid-glass-active pointer-events-none absolute inset-y-1 left-1 w-[calc(50%-4px)] rounded-full transition-transform duration-200 ease-out"
            style={{
              transform:
                glassTint === "tinted" ? "translateX(100%)" : "translateX(0%)",
            }}
          />
          <button
            type="button"
            onClick={() => onChangeGlassTint("clear")}
            title={t("topbar.glassClearTitle")}
            className={`relative z-10 cursor-pointer whitespace-nowrap rounded-full px-2.5 py-1.5 text-[11.5px] font-medium transition-colors duration-200 ${
              glassTint === "clear"
                ? "text-primary"
                : "text-secondary hover:text-primary"
            }`}
          >
            {t("topbar.glassClear")}
          </button>
          <button
            type="button"
            onClick={() => onChangeGlassTint("tinted")}
            title={t("topbar.glassTintedTitle")}
            className={`relative z-10 cursor-pointer whitespace-nowrap rounded-full px-2.5 py-1.5 text-[11.5px] font-medium transition-colors duration-200 ${
              glassTint === "tinted"
                ? "text-primary"
                : "text-secondary hover:text-primary"
            }`}
          >
            {t("topbar.glassTinted")}
          </button>
        </div>

        {/* Dark / Light Theme Switcher */}
        <button
          type="button"
          onClick={onToggleTheme}
          title={
            theme === "dark"
              ? t("topbar.themeSwitchToLight")
              : t("topbar.themeSwitchToDark")
          }
          aria-label={t("topbar.themeToggleAria")}
          className="liquid-glass-pill flex h-9 w-9 cursor-pointer items-center justify-center rounded-full text-secondary hover:text-primary"
        >
          {theme === "dark" ? (
            <Sun className="h-4 w-4 text-amber-300" strokeWidth={1.9} />
          ) : (
            <Moon className="h-4 w-4 text-indigo-500" strokeWidth={1.9} />
          )}
        </button>
      </div>
    </header>
  );
}
