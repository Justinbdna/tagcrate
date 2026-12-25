import { useEffect, useRef, useState } from "react";
import {
  Check,
  ChevronUp,
  Loader2,
  RotateCcw,
  Sparkles,
  Square,
  Upload,
} from "lucide-react";
import { useI18n } from "../../hooks/useI18n";
import type {
  ExportMode,
  HardwareProfile,
  PipelineProgressEvent,
  QueueStats,
} from "../../types/track";
import {
  HARDWARE_PROFILE_LABELS,
  HardwareProfileIcon,
} from "../ui/HardwareIcons";

interface FloatingActionDockProps {
  queueStats: QueueStats;
  protectedCount: number;
  totalSizeLabel: string;
  exportMode: ExportMode;
  hardwareProfile: HardwareProfile;
  notice: string | null;
  isRunningBatch: boolean;
  batchAction: "lookup" | "export" | null;
  batchProgress: PipelineProgressEvent | null;
  onRunLookup: () => void;
  onStopLookup: () => void;
  onRunBatch: () => void;
  onForceRunBatch: () => void;
  onSelectHardwareProfile: (profile: HardwareProfile) => void;
  onOpenSettings: () => void;
  onInspectFailedTracks?: () => void;
}

const PROFILE_OPTIONS: HardwareProfile[] = ["standard", "ipod", "psp"];

export function FloatingActionDock({
  queueStats,
  protectedCount,
  totalSizeLabel,
  exportMode,
  hardwareProfile,
  notice,
  isRunningBatch,
  batchAction,
  batchProgress,
  onRunLookup,
  onStopLookup,
  onRunBatch,
  onForceRunBatch,
  onSelectHardwareProfile,
  onOpenSettings,
  onInspectFailedTracks,
}: FloatingActionDockProps) {
  const { t, tp } = useI18n();
  const [profileMenuOpen, setProfileMenuOpen] = useState(false);
  const profileMenuRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!profileMenuOpen) return;
    const handlePointerDown = (event: MouseEvent) => {
      if (
        profileMenuRef.current &&
        !profileMenuRef.current.contains(event.target as Node)
      ) {
        setProfileMenuOpen(false);
      }
    };
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") setProfileMenuOpen(false);
    };
    window.addEventListener("mousedown", handlePointerDown);
    window.addEventListener("keydown", handleKeyDown);
    return () => {
      window.removeEventListener("mousedown", handlePointerDown);
      window.removeEventListener("keydown", handleKeyDown);
    };
  }, [profileMenuOpen]);

  const resolvedCount =
    queueStats.identifiedCount +
    queueStats.exportedCount +
    queueStats.needsReviewCount +
    queueStats.failedCount;
  const hasAnyProcessed = resolvedCount > 0;
  const isAllExported =
    queueStats.totalCount > 0 &&
    queueStats.exportedCount === queueStats.totalCount &&
    !isRunningBatch;

  const progressPercent = isRunningBatch
    ? (batchProgress?.percent ?? 0)
    : queueStats.totalCount > 0
      ? Math.round((resolvedCount / queueStats.totalCount) * 100)
      : 0;

  let progressLabel: string;
  if (isRunningBatch && batchProgress) {
    const verb =
      batchAction === "lookup" ? t("dock.verbLookup") : t("dock.verbExport");
    progressLabel = t("dock.progressRunning", {
      verb,
      current: batchProgress.currentIndex,
      total: batchProgress.totalTracks,
      percent: batchProgress.percent,
      fileName: batchProgress.currentFileName,
    });
  } else if (isRunningBatch) {
    progressLabel =
      batchAction === "lookup"
        ? t("dock.lookupRunning")
        : t("dock.exportPreparing");
  } else if (hasAnyProcessed) {
    const parts: string[] = [];
    if (queueStats.pendingCount > 0) {
      parts.push(t("dock.pendingCount", { count: queueStats.pendingCount }));
    }
    if (queueStats.identifiedCount > 0) {
      parts.push(
        tp(
          "dock.identifiedCount.one",
          "dock.identifiedCount.other",
          queueStats.identifiedCount,
        ),
      );
    }
    if (queueStats.exportedCount > 0) {
      parts.push(
        tp(
          "dock.exportedCount.one",
          "dock.exportedCount.other",
          queueStats.exportedCount,
        ),
      );
    }
    if (queueStats.needsReviewCount > 0) {
      parts.push(
        t("dock.needsReviewCount", { count: queueStats.needsReviewCount }),
      );
    }
    if (queueStats.failedCount > 0) {
      parts.push(
        tp(
          "dock.failedCount.one",
          "dock.failedCount.other",
          queueStats.failedCount,
        ),
      );
    }
    progressLabel = parts.join(" · ");
  } else {
    progressLabel = notice ?? t("dock.readyNotice");
  }

  const showForceRetry =
    !isRunningBatch &&
    (queueStats.exportedCount > 0 || queueStats.failedCount > 0);

  return (
    <footer className="liquid-glass flex shrink-0 flex-wrap items-center justify-between gap-4 rounded-[22px] px-5 py-3.5">
      {/* Left: Single-source queue metrics & real-time progress bar */}
      <div className="relative z-10 min-w-0 flex-1">
        <div className="flex flex-wrap items-center gap-x-1.5 gap-y-1 text-[12px] font-medium text-primary">
          <span className="numeric-tabular">
            {tp(
              "common.trackCount.one",
              "common.trackCount.other",
              queueStats.totalCount,
            )}
          </span>
          <span className="text-muted">·</span>
          <span className="numeric-tabular text-secondary">{totalSizeLabel}</span>
          <span className="text-muted">·</span>
          <span className="text-secondary">
            {t("common.exportModeLabel", {
              mode:
                exportMode === "dynamic"
                  ? t("common.exportDynamic")
                  : t("common.exportFlat"),
            })}
          </span>
          <span className="text-muted">·</span>
          <button
            type="button"
            onClick={onOpenSettings}
            title={t("dock.openProfileSettingsTitle")}
            className="cursor-pointer whitespace-nowrap rounded-full border border-[var(--content-border)] bg-[var(--content-card-bg)] px-2 py-0.5 text-[11px] font-semibold text-primary transition-colors hover:bg-[var(--content-card-hover)]"
          >
            {HARDWARE_PROFILE_LABELS[hardwareProfile]}
          </button>
          {protectedCount > 0 && (
            <>
              <span className="text-muted">·</span>
              <span className="text-semantic-warning font-semibold">
                {tp(
                  "dock.protectedCount.one",
                  "dock.protectedCount.other",
                  protectedCount,
                )}
              </span>
            </>
          )}
        </div>

        {/* Real-time progress bar */}
        <div className="mt-2 flex min-w-0 items-center gap-3">
          <div className="h-1.5 w-28 shrink-0 overflow-hidden rounded-full bg-white/10 sm:w-36">
            <div
              className={`h-full rounded-full transition-all duration-300 ${
                isAllExported
                  ? "bg-gradient-to-r from-emerald-400 to-sky-400"
                  : "bg-gradient-to-r from-sky-400 to-blue-500"
              }`}
              style={{ width: `${progressPercent}%` }}
            />
          </div>
          <span
            className="min-w-0 flex-1 truncate text-[11px] tabular-nums text-muted"
            title={progressLabel}
          >
            {progressLabel}
          </span>
          {!isRunningBatch && queueStats.failedCount > 0 && onInspectFailedTracks && (
            <button
              type="button"
              onClick={onInspectFailedTracks}
              title={t("dock.inspectFailedTitle")}
              className="badge-danger shrink-0 cursor-pointer whitespace-nowrap rounded-full border px-2 py-0.5 text-[10.5px] font-semibold transition-transform hover:scale-105"
            >
              {tp(
                "dock.failedCount.one",
                "dock.failedCount.other",
                queueStats.failedCount,
              )}
            </button>
          )}
        </div>
      </div>

      {/* Right: Profile switcher popover + conditional Reset + Identifier + Exporter */}
      <div className="relative z-10 flex shrink-0 items-center gap-2">
        <div ref={profileMenuRef} className="relative">
          <button
            type="button"
            disabled={isRunningBatch}
            onClick={() => setProfileMenuOpen((prev) => !prev)}
            aria-haspopup="listbox"
            aria-expanded={profileMenuOpen}
            title={t("dock.changeProfileTitle")}
            className="liquid-glass-pill flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3.5 py-2 text-[12px] font-medium text-primary disabled:cursor-not-allowed disabled:opacity-45"
          >
            <HardwareProfileIcon
              profile={hardwareProfile}
              className="text-semantic-info h-3.5 w-3.5 shrink-0"
            />
            <span>{HARDWARE_PROFILE_LABELS[hardwareProfile]}</span>
            <ChevronUp
              className={`h-3 w-3 text-secondary transition-transform duration-150 ${
                profileMenuOpen ? "rotate-180" : ""
              }`}
            />
          </button>

          {profileMenuOpen && (
            <div
              role="listbox"
              aria-label={t("dock.profileMenuAria")}
              className="modal-surface origin-bottom-right absolute bottom-full right-0 z-40 mb-2 w-40 rounded-[16px] p-1.5"
            >
              {PROFILE_OPTIONS.map((profileId) => {
                const isSelected = hardwareProfile === profileId;
                return (
                  <button
                    key={profileId}
                    type="button"
                    role="option"
                    aria-selected={isSelected}
                    onClick={() => {
                      onSelectHardwareProfile(profileId);
                      setProfileMenuOpen(false);
                    }}
                    className={`flex w-full cursor-pointer items-center justify-between gap-2 rounded-[10px] px-3 py-2 text-left text-[12px] font-medium transition-colors ${
                      isSelected
                        ? "bg-sky-500/15 text-primary"
                        : "text-secondary hover:bg-[var(--content-card-hover)] hover:text-primary"
                    }`}
                  >
                    <span className="flex items-center gap-2">
                      <HardwareProfileIcon
                        profile={profileId}
                        className={`h-4 w-4 shrink-0 ${
                          isSelected ? "text-semantic-info" : "text-muted"
                        }`}
                      />
                      <span>{HARDWARE_PROFILE_LABELS[profileId]}</span>
                    </span>
                    {isSelected && (
                      <Check className="text-semantic-info h-3.5 w-3.5 shrink-0" />
                    )}
                  </button>
                );
              })}
            </div>
          )}
        </div>

        {showForceRetry && (
          <button
            type="button"
            onClick={onForceRunBatch}
            title={t("dock.retryAllTitle")}
            aria-label={t("dock.retryAllAria")}
            className="liquid-glass-pill flex h-9 w-9 cursor-pointer items-center justify-center rounded-full text-secondary hover:text-primary"
          >
            <RotateCcw className="h-3.5 w-3.5" strokeWidth={1.9} />
          </button>
        )}

        {isRunningBatch && batchAction === "lookup" && (
          <button
            type="button"
            onClick={onStopLookup}
            title={t("dock.stopLookupTitle")}
            aria-label={t("dock.stopLookupAria")}
            className="btn-semantic-danger flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3.5 py-2 text-[12px] font-semibold"
          >
            <Square className="h-3 w-3 fill-current" strokeWidth={2} />
            <span>{t("dock.stop")}</span>
          </button>
        )}

        <button
          type="button"
          onClick={onRunLookup}
          disabled={isRunningBatch || queueStats.identifiableCount === 0}
          title={t("dock.lookupTitle")}
          className="liquid-glass-pill flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-4 py-2 text-[12.5px] font-medium text-primary disabled:cursor-not-allowed disabled:opacity-45"
        >
          {isRunningBatch && batchAction === "lookup" ? (
            <Loader2 className="h-3.5 w-3.5 animate-spin text-sky-400" />
          ) : (
            <Sparkles className="h-3.5 w-3.5 text-sky-400" strokeWidth={1.9} />
          )}
          <span>
            {queueStats.identifiableCount > 0
              ? t("dock.lookupWithCount", {
                  count: queueStats.identifiableCount,
                })
              : t("dock.lookup")}
          </span>
        </button>

        <button
          type="button"
          onClick={onRunBatch}
          disabled={isRunningBatch || queueStats.exportableCount === 0}
          title={
            queueStats.isReexportMode
              ? t("dock.reexportTitle")
              : t("dock.exportTitle")
          }
          className="liquid-glass-primary flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-4 py-2 text-[12.5px] font-semibold disabled:cursor-not-allowed disabled:opacity-55"
        >
          {isRunningBatch && batchAction === "export" ? (
            <Loader2 className="h-3.5 w-3.5 animate-spin" strokeWidth={2} />
          ) : (
            <Upload className="h-3.5 w-3.5" strokeWidth={2} />
          )}
          <span>
            {queueStats.exportableCount > 0
              ? queueStats.isReexportMode
                ? t("dock.reexportWithCount", {
                    count: queueStats.exportableCount,
                  })
                : t("dock.exportWithCount", {
                    count: queueStats.exportableCount,
                  })
              : t("dock.export")}
          </span>
        </button>
      </div>
    </footer>
  );
}
