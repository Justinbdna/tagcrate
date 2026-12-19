import { ArrowLeft, FolderTree, Layers, Moon, Sun } from "lucide-react";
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

const VIEW_TITLES: Record<AppView, { title: string; subtitle: string }> = {
  library: {
    title: "Bibliothèque audio",
    subtitle: "Glissez vos dossiers ou morceaux pour préparer le tagging",
  },
  playlists: {
    title: "Playlists",
    subtitle: "Organisez vos sets et exportez en .m3u8 pour iTunes, Musique ou PSP",
  },
  review: {
    title: "File de révision",
    subtitle: "Édition manuelle des titres ambigus et versions alternatives",
  },
  duplicates: {
    title: "Comparateur multiples",
    subtitle: "Écoutez et arbitrez vos doublons et multiples",
  },
  settings: {
    title: "Paramètres",
    subtitle: "Apparence Liquid Glass, profil d'export et clés API locales",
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
  const meta = VIEW_TITLES[activeView];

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
              <span>Retour à la Bibliothèque</span>
            </button>
          )}

        <div className="min-w-0">
          <h2 className="truncate text-[17px] font-semibold tracking-[-0.02em] text-primary">
            {meta.title}
          </h2>
          <p className="truncate text-[12px] text-secondary">{meta.subtitle}</p>
        </div>
      </div>

      {/* Interactive Liquid Glass Controls */}
      <div className="relative z-10 flex flex-wrap items-center gap-2.5">
        {/* Segmented Control: Dynamic vs Flat Export Mode with smooth sliding pill */}
        <div
          className="liquid-glass-pill relative grid grid-cols-2 items-center rounded-full p-1"
          role="group"
          aria-label="Mode d'arborescence d'export"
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
            title="Export / Artiste / Album / Artiste - Titre"
            className={`relative z-10 flex cursor-pointer items-center justify-center gap-1.5 whitespace-nowrap rounded-full px-3 py-1.5 text-[12px] font-medium transition-colors duration-200 ${
              exportMode === "dynamic"
                ? "text-primary"
                : "text-secondary hover:text-primary"
            }`}
          >
            <FolderTree className="h-3.5 w-3.5" strokeWidth={1.9} />
            <span>Dynamique</span>
          </button>

          <button
            type="button"
            onClick={() => onChangeExportMode("flat")}
            title="Export / Artiste - Titre (tout dans un seul dossier)"
            className={`relative z-10 flex cursor-pointer items-center justify-center gap-1.5 whitespace-nowrap rounded-full px-3 py-1.5 text-[12px] font-medium transition-colors duration-200 ${
              exportMode === "flat"
                ? "text-primary"
                : "text-secondary hover:text-primary"
            }`}
          >
            <Layers className="h-3.5 w-3.5" strokeWidth={1.9} />
            <span>Plat</span>
          </button>
        </div>

        {/* Glass Tint Segmented Control: Translucide vs Teinté */}
        <div
          className="liquid-glass-pill relative grid grid-cols-2 items-center rounded-full p-1"
          role="group"
          aria-label="Densité du verre Liquid Glass"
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
            title="Effet verre translucide (Acrylic)"
            className={`relative z-10 cursor-pointer whitespace-nowrap rounded-full px-2.5 py-1.5 text-[11.5px] font-medium transition-colors duration-200 ${
              glassTint === "clear"
                ? "text-primary"
                : "text-secondary hover:text-primary"
            }`}
          >
            Translucide
          </button>
          <button
            type="button"
            onClick={() => onChangeGlassTint("tinted")}
            title="Effet verre teinté plus lisible (Mica)"
            className={`relative z-10 cursor-pointer whitespace-nowrap rounded-full px-2.5 py-1.5 text-[11.5px] font-medium transition-colors duration-200 ${
              glassTint === "tinted"
                ? "text-primary"
                : "text-secondary hover:text-primary"
            }`}
          >
            Teinté
          </button>
        </div>

        {/* Dark / Light Theme Switcher */}
        <button
          type="button"
          onClick={onToggleTheme}
          title={
            theme === "dark"
              ? "Passer en mode clair"
              : "Passer en mode sombre"
          }
          aria-label="Basculer le thème clair/sombre"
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
