import { useState } from "react";
import { AlertTriangle, Check, Copy, Download, Loader2, X } from "lucide-react";
import { useI18n } from "../../hooks/useI18n";
import type {
  DependencyProgressEvent,
  DependencyTool,
  RuntimeDependenciesStatus,
} from "../../types/track";

interface DependencyBannerProps {
  status: RuntimeDependenciesStatus | null;
  progress?: Partial<Record<DependencyTool, DependencyProgressEvent>>;
  isInstalling?: boolean;
  onAutoInstall: () => void;
  onDismiss: () => void;
}

export function DependencyBanner({
  status,
  progress,
  isInstalling = false,
  onAutoInstall,
  onDismiss,
}: DependencyBannerProps) {
  const { t } = useI18n();
  const [copied, setCopied] = useState(false);

  if (!status || status.allAvailable) return null;

  const missing: string[] = [];
  if (!status.ffmpeg.available) missing.push("ffmpeg");
  if (!status.ytdlp.available) missing.push("yt-dlp");

  if (missing.length === 0) return null;

  const installCmd = status.installCommand ?? "";
  const activeProgress =
    (progress?.ffmpeg && progress.ffmpeg.stage !== "completed"
      ? progress.ffmpeg
      : null) ??
    (progress?.["yt-dlp"] && progress["yt-dlp"].stage !== "completed"
      ? progress["yt-dlp"]
      : null);

  const handleCopy = async () => {
    if (!installCmd) return;
    try {
      await navigator.clipboard.writeText(installCmd);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 2000);
    } catch {
      // Fallback silencieux si le presse-papiers est indisponible
    }
  };

  return (
    <div
      role="status"
      className="modal-surface flex shrink-0 flex-wrap items-center justify-between gap-2.5 rounded-[16px] px-4 py-2.5 text-[12px]"
    >
      <div className="flex min-w-0 flex-wrap items-center gap-2">
        <AlertTriangle className="text-semantic-warning h-4 w-4 shrink-0" />
        <span className="font-medium text-primary">
          {missing.length > 1
            ? t("deps.missingPlural", { tools: missing.join(t("deps.and")) })
            : t("deps.missingSingle", { tool: missing[0] })}
        </span>
        <button
          type="button"
          disabled={isInstalling}
          onClick={onAutoInstall}
          className="liquid-glass-primary inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3 py-1 text-[11.5px] font-semibold disabled:cursor-wait disabled:opacity-70"
        >
          {isInstalling ? (
            <>
              <Loader2 className="h-3 w-3 animate-spin" />
              <span>
                {activeProgress
                  ? `${activeProgress.tool} · ${activeProgress.percent}%`
                  : t("common.installing")}
              </span>
            </>
          ) : (
            <>
              <Download className="h-3 w-3" />
              <span>{t("deps.autoInstall")}</span>
            </>
          )}
        </button>
        {installCmd && (
          <div className="modal-subcard inline-flex items-center gap-1.5 rounded-full px-3 py-1">
            <code className="font-mono text-[11px] font-medium text-primary">
              {installCmd}
            </code>
            <button
              type="button"
              onClick={() => void handleCopy()}
              title={t("deps.copyInstallCmd")}
              aria-label={t("deps.copyInstallCmd")}
              className="flex h-5 w-5 cursor-pointer items-center justify-center rounded-full text-secondary transition-colors hover:bg-black/10 hover:text-primary dark:hover:bg-white/10"
            >
              {copied ? (
                <Check className="text-semantic-success h-3 w-3" />
              ) : (
                <Copy className="h-3 w-3" />
              )}
            </button>
          </div>
        )}
      </div>

      <button
        type="button"
        onClick={onDismiss}
        aria-label={t("deps.dismissAria")}
        className="flex h-6 w-6 shrink-0 cursor-pointer items-center justify-center rounded-full text-secondary transition-colors hover:bg-black/10 hover:text-primary dark:hover:bg-white/10"
      >
        <X className="h-3.5 w-3.5" />
      </button>
    </div>
  );
}
