import { createPortal } from "react-dom";
import { Download, Loader2, RefreshCw, Sparkles } from "lucide-react";
import type {
  BinaryDependencyStatus,
  DependencyProgressEvent,
  DependencyTool,
  RuntimeDependenciesStatus,
} from "../../types/track";

export const ESSENTIAL_TOOLS_META: Array<{
  tool: DependencyTool;
  label: string;
  subtitle: string;
}> = [
  {
    tool: "ffmpeg",
    label: "FFmpeg",
    subtitle:
      "Conversion MP3 320k, profils iPod/PSP et redimensionnement des pochettes.",
  },
  {
    tool: "yt-dlp",
    label: "yt-dlp",
    subtitle:
      "Recherche étendue sur YouTube et SoundCloud pour les titres rares.",
  },
];

interface WelcomeDepsModalProps {
  open: boolean;
  status: RuntimeDependenciesStatus | null;
  progress: Partial<Record<DependencyTool, DependencyProgressEvent>>;
  installingTools: Partial<Record<DependencyTool, boolean>>;
  errorMessage: string | null;
  onInstallAll: () => void;
  onDismissLater: () => void;
}

export function WelcomeDepsModal({
  open,
  status,
  progress,
  installingTools,
  errorMessage,
  onInstallAll,
  onDismissLater,
}: WelcomeDepsModalProps) {
  if (!open || !status || status.allAvailable) {
    return null;
  }

  const isInstalling = Boolean(
    installingTools.ffmpeg || installingTools["yt-dlp"],
  );
  const hasError = Boolean(errorMessage);

  const getToolStatus = (tool: DependencyTool): BinaryDependencyStatus =>
    tool === "ffmpeg" ? status.ffmpeg : status.ytdlp;

  return createPortal(
    <div
      role="dialog"
      aria-modal="true"
      aria-labelledby="welcome-deps-title"
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/45 p-4 backdrop-blur-sm"
    >
      <div className="modal-surface relative w-full max-w-lg overflow-hidden rounded-[24px] p-6">
        <div className="flex flex-col gap-5">
          {/* Header */}
          <div className="flex items-start gap-3.5">
            <div className="liquid-glass-primary flex h-11 w-11 shrink-0 items-center justify-center rounded-[14px]">
              <Sparkles className="h-5 w-5 text-white" strokeWidth={2} />
            </div>
            <div className="min-w-0 flex-1">
              <h2
                id="welcome-deps-title"
                className="text-[17px] font-semibold tracking-tight text-primary"
              >
                Bienvenue dans Tagmaster DJ
              </h2>
              <p className="mt-1 text-[12.5px] leading-relaxed text-secondary">
                Installez FFmpeg et yt-dlp en 1 clic pour activer toutes les
                fonctions (conversion MP3 320k, profils iPod/PSP, pochettes et
                recherche YouTube/SoundCloud).
              </p>
            </div>
          </div>

          {/* 2 Essential Component Rows */}
          <div className="modal-subcard divide-y divide-[var(--content-divider)] rounded-[14px] px-4 py-1">
            {ESSENTIAL_TOOLS_META.map(({ tool, label, subtitle }) => {
              const toolStatus = getToolStatus(tool);
              const isBusy = Boolean(installingTools[tool]);
              const toolProgress = progress[tool];
              const showProgress =
                isBusy && toolProgress && toolProgress.stage !== "error";

              const source = toolStatus.source;
              const versionSuffix = toolStatus.version
                ? ` · v${toolStatus.version}`
                : "";
              const badgeText =
                source === "managed"
                  ? `Intégré${versionSuffix}`
                  : source === "system"
                    ? `Système${versionSuffix}`
                    : "Absent";
              const badgeClass =
                source === "managed"
                  ? "badge-success"
                  : source === "system"
                    ? "badge-info"
                    : "badge-warning";

              return (
                <div key={tool} className="flex flex-col gap-2 py-3">
                  <div className="flex items-start justify-between gap-3">
                    <div className="min-w-0 flex-1">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="text-[13px] font-semibold text-primary">
                          {label}
                        </span>
                        <span
                          title={toolStatus.binaryPath ?? undefined}
                          className={`rounded-full border px-2.5 py-0.5 text-[10.5px] font-semibold ${badgeClass}`}
                        >
                          {badgeText}
                        </span>
                      </div>
                      <p className="mt-0.5 text-[11.5px] leading-snug text-secondary">
                        {subtitle}
                      </p>
                    </div>

                    {isBusy && (
                      <span className="inline-flex shrink-0 items-center gap-1.5 pt-0.5 text-[11.5px] font-medium text-secondary tabular-nums">
                        <Loader2 className="h-3.5 w-3.5 animate-spin text-[var(--accent-primary)]" />
                        <span>
                          {toolProgress ? `${toolProgress.percent}%` : "…"}
                        </span>
                      </span>
                    )}
                  </div>

                  {showProgress && (
                    <div className="flex items-center gap-2.5">
                      <div className="h-1 flex-1 overflow-hidden rounded-full bg-[var(--content-bg)]">
                        <div
                          className="h-full rounded-full bg-[var(--accent-primary)] transition-all duration-200"
                          style={{
                            width: `${Math.max(4, Math.min(100, toolProgress.percent))}%`,
                          }}
                        />
                      </div>
                      <span className="shrink-0 text-[10.5px] text-muted">
                        {toolProgress.message}
                      </span>
                    </div>
                  )}
                </div>
              );
            })}
          </div>

          {errorMessage && (
            <div className="badge-danger rounded-[12px] border px-3.5 py-2 text-[12px] leading-snug">
              {errorMessage}
            </div>
          )}

          {/* Actions */}
          <div className="flex flex-wrap items-center justify-end gap-2.5 pt-0.5">
            <button
              type="button"
              onClick={onDismissLater}
              className="liquid-glass-pill cursor-pointer rounded-full px-4 py-2 text-[12.5px] font-medium text-primary"
            >
              Plus tard
            </button>
            <button
              type="button"
              disabled={isInstalling}
              onClick={onInstallAll}
              className="liquid-glass-primary flex cursor-pointer items-center gap-2 rounded-full px-5 py-2 text-[12.5px] font-semibold disabled:cursor-wait disabled:opacity-65"
            >
              {isInstalling ? (
                <>
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  <span>Installation en cours…</span>
                </>
              ) : hasError ? (
                <>
                  <RefreshCw className="h-3.5 w-3.5" />
                  <span>Réessayer</span>
                </>
              ) : (
                <>
                  <Download className="h-3.5 w-3.5" />
                  <span>Tout installer</span>
                </>
              )}
            </button>
          </div>
        </div>
      </div>
    </div>,
    document.body,
  );
}
