import {
  Copy,
  Disc3,
  ExternalLink,
  FolderOutput,
  Library,
  ListChecks,
  ListMusic,
  Settings,
} from "lucide-react";
import { useI18n } from "../../hooks/useI18n";
import type { AppView, HealthStatus } from "../../types/track";

interface SidebarProps {
  activeView: AppView;
  onSelectView: (view: AppView) => void;
  trackCount: number;
  playlistCount: number;
  reviewCount: number;
  duplicateGroupCount: number;
  health: HealthStatus | null;
  exportDirPath: string;
  onOpenExportFolder: () => void;
}

function getFolderDisplayName(fullPath: string): string {
  const trimmed = fullPath.trim().replace(/[\\/]+$/, "");
  if (!trimmed) return "TagCrate_Export";
  const parts = trimmed.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? trimmed;
}

export function Sidebar({
  activeView,
  onSelectView,
  trackCount,
  playlistCount,
  reviewCount,
  duplicateGroupCount,
  health,
  exportDirPath,
  onOpenExportFolder,
}: SidebarProps) {
  const { t } = useI18n();
  const exportFolderName = getFolderDisplayName(exportDirPath);
  const navItems: {
    id: AppView;
    label: string;
    icon: typeof Library;
    badge?: number;
    badgeClass?: string;
  }[] = [
    {
      id: "library",
      label: t("nav.library"),
      icon: Library,
      badge: trackCount > 0 ? trackCount : undefined,
    },
    {
      id: "playlists",
      label: t("nav.playlists"),
      icon: ListMusic,
      badge: playlistCount > 0 ? playlistCount : undefined,
    },
    {
      id: "review",
      label: t("nav.review"),
      icon: ListChecks,
      badge: reviewCount > 0 ? reviewCount : undefined,
    },
    ...(duplicateGroupCount > 0
      ? [
          {
            id: "duplicates" as AppView,
            label: t("nav.duplicates"),
            icon: Copy,
            badge: duplicateGroupCount,
            badgeClass: "badge-duplicate border",
          },
        ]
      : []),
    {
      id: "settings",
      label: t("nav.settings"),
      icon: Settings,
    },
  ];

  return (
    <aside className="liquid-glass flex h-full w-[240px] shrink-0 flex-col justify-between rounded-[24px] p-3.5">
      {/* Top: Brand + Navigation */}
      <div className="relative z-10 flex flex-col gap-5">
        <div className="flex items-center gap-3 px-1.5 pt-1">
          <div className="liquid-glass-primary flex h-10 w-10 shrink-0 items-center justify-center rounded-[14px]">
            <Disc3 className="h-5 w-5 text-white" strokeWidth={1.9} />
          </div>
          <div className="min-w-0">
            <h1 className="truncate text-[15px] font-semibold tracking-tight text-primary">
              TagCrate
            </h1>
            <p className="truncate text-[11px] font-medium text-muted">
              Local-First · v{health?.version ?? "0.6.1"}
            </p>
          </div>
        </div>

        <nav className="flex flex-col gap-1" aria-label={t("nav.ariaLabel")}>
          <span className="px-2.5 pb-1 text-[10px] font-semibold uppercase tracking-[0.14em] text-muted">
            {t("nav.workspace")}
          </span>
          {navItems.map((item) => {
            const Icon = item.icon;
            const isActive = activeView === item.id;
            return (
              <button
                key={item.id}
                type="button"
                onClick={() => onSelectView(item.id)}
                className={`group flex w-full cursor-pointer items-center justify-between whitespace-nowrap rounded-[12px] px-3 py-2.5 text-left text-[13px] font-medium transition-all duration-180 active:scale-[0.98] ${
                  isActive
                    ? "liquid-glass-active text-primary"
                    : "border border-transparent text-secondary hover:bg-white/[0.06] hover:text-primary"
                }`}
              >
                <span className="flex items-center gap-2.5">
                  <Icon
                    className={`h-[17px] w-[17px] transition-colors ${
                      isActive ? "text-sky-400" : "text-muted group-hover:text-secondary"
                    }`}
                    strokeWidth={1.85}
                  />
                  <span>{item.label}</span>
                </span>

                {item.badge !== undefined && (
                  <span
                    className={`numeric-tabular shrink-0 rounded-full px-2 py-0.5 text-[10px] font-semibold ${
                      item.badgeClass ?? "bg-sky-500/20 text-sky-400"
                    }`}
                  >
                    {item.badge}
                  </span>
                )}
              </button>
            );
          })}
        </nav>
      </div>

      {/* Bottom: Compact clickable export shortcut */}
      <button
        type="button"
        onClick={onOpenExportFolder}
        title={t("nav.openExportFolder", {
          path: exportDirPath || "Documents/TagCrate_Export",
        })}
        className="liquid-glass-pill group relative z-10 flex w-full cursor-pointer items-center justify-between gap-2 rounded-full px-3.5 py-2 text-[11.5px] font-medium text-secondary hover:text-primary"
      >
        <span className="flex min-w-0 items-center gap-2">
          <FolderOutput
            className="h-3.5 w-3.5 shrink-0 text-sky-400"
            strokeWidth={1.9}
          />
          <span className="truncate font-mono text-[11px]">
            {exportFolderName}
          </span>
        </span>
        <ExternalLink className="h-3 w-3 shrink-0 text-muted opacity-70 transition-opacity group-hover:opacity-100" />
      </button>
    </aside>
  );
}
