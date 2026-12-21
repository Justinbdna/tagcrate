import { useEffect, useRef, useState, type CSSProperties } from "react";
import {
  Check,
  ChevronDown,
  Copy,
  Cpu,
  Download,
  ExternalLink,
  Eye,
  EyeOff,
  FileSpreadsheet,
  FolderOpen,
  FolderTree,
  Globe,
  HelpCircle,
  Info,
  KeyRound,
  Layers,
  Loader2,
  Moon,
  Plug,
  RefreshCw,
  RotateCcw,
  ShieldCheck,
  Sparkles,
  Sun,
  Terminal,
  Trash2,
  Unplug,
  Volume1,
  Volume2,
  VolumeX,
  Wrench,
} from "lucide-react";
import { useAudioSettings } from "../../hooks/useAudioSettings";
import { useI18n } from "../../hooks/useI18n";
import type { TranslationKey } from "../../i18n";
import {
  formatAudioVolumeLabel,
  getAudioVolumeIconLevel,
  getEffectiveAudioVolume,
} from "../../utils/audioSettings";
import {
  checkFfmpegStatus,
  getApiKeysSettings,
  isTauriEnvironment,
  saveDiscogsToken,
  saveGeniusApiKey,
} from "../../services/tauriBridge";
import type {
  AudioNormalizationMode,
  BinaryDependencyStatus,
  DependencyProgressEvent,
  DependencyTool,
  ExportFormatMode,
  ExportMode,
  FfmpegStatus,
  GlassTint,
  HardwareProfile,
  KeyFormat,
  LibraryIndexFormat,
  McpServerStatus,
  RuntimeDependenciesStatus,
  RuntimeDependencyUpdates,
  ThemeMode,
} from "../../types/track";
import {
  HARDWARE_PROFILE_LABELS,
  HardwareProfileIcon,
} from "../ui/HardwareIcons";
import { ESSENTIAL_TOOLS_META } from "../modals/WelcomeDepsModal";
import { AiAssistantCard } from "./AiAssistantCard";

interface SettingsViewProps {
  theme: ThemeMode;
  onSelectTheme: (theme: ThemeMode) => void;
  glassTint: GlassTint;
  onSelectGlassTint: (tint: GlassTint) => void;
  proDjMode: boolean;
  onToggleProDjMode: (enabled: boolean) => void;
  exportMode: ExportMode;
  onSelectExportMode: (mode: ExportMode) => void;
  exportDirPath: string;
  isCustomExportDir: boolean;
  onPickExportDir: () => void;
  onResetExportDir: () => void;
  onOpenExportFolder: () => void;
  formatMode: ExportFormatMode;
  onSelectFormatMode: (mode: ExportFormatMode) => void;
  hardwareProfile: HardwareProfile;
  onSelectHardwareProfile: (profile: HardwareProfile) => void;
  normalizationMode: AudioNormalizationMode;
  onSelectNormalizationMode: (mode: AudioNormalizationMode) => void;
  keyFormat: KeyFormat;
  onSelectKeyFormat: (format: KeyFormat) => void;
  depsStatus: RuntimeDependenciesStatus | null;
  depsUpdates: RuntimeDependencyUpdates | null;
  isCheckingDepsUpdates: boolean;
  depsProgress: Partial<Record<DependencyTool, DependencyProgressEvent>>;
  installingTools: Partial<Record<DependencyTool, boolean>>;
  depsError: string | null;
  onInstallDependency: (tool: DependencyTool) => void;
  onCheckDepsUpdates: () => void;
  onRemoveManagedDependency: (tool: DependencyTool) => void;
  mcpStatus: McpServerStatus | null;
  isTogglingMcp: boolean;
  mcpError: string | null;
  onToggleMcpServer: (enable: boolean) => void;
  onDisconnectMcpClient: (sessionId: string) => void;
  onCopyMcpConfig: (snippet: string) => void;
  libraryTrackCount: number;
  onExportLibraryIndex: (format: LibraryIndexFormat) => Promise<void>;
  appVersion: string;
}

function parseNumericVersion(raw?: string): number[] | null {
  if (!raw) return null;
  const cleaned = raw.trim().replace(/^[vVnN]+/, "");
  const core = cleaned.split(/[-+\s]/)[0]?.trim();
  if (!core) return null;
  const parts = core.split(".");
  const nums: number[] = [];
  for (const seg of parts) {
    if (!/^\d+$/.test(seg)) return null;
    nums.push(Number.parseInt(seg, 10));
  }
  return nums.length > 0 ? nums : null;
}

function isRemoteVersionStrictlyNewer(
  installed?: string,
  latest?: string,
): boolean | null {
  const a = parseNumericVersion(installed);
  const b = parseNumericVersion(latest);
  if (!a || !b) return null;
  const maxLen = Math.max(a.length, b.length);
  for (let i = 0; i < maxLen; i += 1) {
    const va = a[i] ?? 0;
    const vb = b[i] ?? 0;
    if (vb > va) return true;
    if (vb < va) return false;
  }
  return false;
}

const AUDIO_FORMAT_OPTIONS: ReadonlyArray<{
  id: ExportFormatMode;
  labelKey: TranslationKey;
  titleKey: TranslationKey;
  pspSupported: boolean;
}> = [
  {
    id: "passthrough",
    labelKey: "settings.hardware.format.passthrough.label",
    titleKey: "settings.hardware.format.passthrough.title",
    pspSupported: false,
  },
  {
    id: "force_mp3",
    labelKey: "settings.hardware.format.force_mp3.label",
    titleKey: "settings.hardware.format.force_mp3.title",
    pspSupported: true,
  },
  {
    id: "mp3_192",
    labelKey: "settings.hardware.format.mp3_192.label",
    titleKey: "settings.hardware.format.mp3_192.title",
    pspSupported: true,
  },
  {
    id: "mp3_128",
    labelKey: "settings.hardware.format.mp3_128.label",
    titleKey: "settings.hardware.format.mp3_128.title",
    pspSupported: true,
  },
  {
    id: "aac_256",
    labelKey: "settings.hardware.format.aac_256.label",
    titleKey: "settings.hardware.format.aac_256.title",
    pspSupported: false,
  },
];

const HARDWARE_PROFILE_INFO: Record<
  HardwareProfile,
  { titleKey: TranslationKey; bulletKeys: TranslationKey[] }
> = {
  standard: {
    titleKey: "settings.hardware.standard.title",
    bulletKeys: [
      "settings.hardware.standard.b1",
      "settings.hardware.standard.b2",
      "settings.hardware.standard.b3",
      "settings.hardware.standard.b4",
    ],
  },
  ipod: {
    titleKey: "settings.hardware.ipod.title",
    bulletKeys: [
      "settings.hardware.ipod.b1",
      "settings.hardware.ipod.b2",
      "settings.hardware.ipod.b3",
      "settings.hardware.ipod.b4",
    ],
  },
  psp: {
    titleKey: "settings.hardware.psp.title",
    bulletKeys: [
      "settings.hardware.psp.b1",
      "settings.hardware.psp.b2",
      "settings.hardware.psp.b3",
      "settings.hardware.psp.b4",
    ],
  },
};

const PROFILE_ORDER: HardwareProfile[] = ["standard", "ipod", "psp"];

const NORMALIZATION_OPTIONS: ReadonlyArray<{
  id: AudioNormalizationMode;
  labelKey: TranslationKey;
  titleKey: TranslationKey;
}> = [
  {
    id: "off",
    labelKey: "settings.hardware.norm.off.label",
    titleKey: "settings.hardware.norm.off.title",
  },
  {
    id: "replay_gain",
    labelKey: "settings.hardware.norm.replay_gain.label",
    titleKey: "settings.hardware.norm.replay_gain.title",
  },
  {
    id: "loudnorm",
    labelKey: "settings.hardware.norm.loudnorm.label",
    titleKey: "settings.hardware.norm.loudnorm.title",
  },
];

export function SettingsView({
  theme,
  onSelectTheme,
  glassTint,
  onSelectGlassTint,
  proDjMode,
  onToggleProDjMode,
  exportMode,
  onSelectExportMode,
  exportDirPath,
  isCustomExportDir,
  onPickExportDir,
  onResetExportDir,
  onOpenExportFolder,
  formatMode,
  onSelectFormatMode,
  hardwareProfile,
  onSelectHardwareProfile,
  normalizationMode,
  onSelectNormalizationMode,
  keyFormat,
  onSelectKeyFormat,
  depsStatus,
  depsUpdates,
  isCheckingDepsUpdates,
  depsProgress,
  installingTools,
  depsError,
  onInstallDependency,
  onCheckDepsUpdates,
  onRemoveManagedDependency,
  mcpStatus,
  isTogglingMcp,
  mcpError,
  onToggleMcpServer,
  onDisconnectMcpClient,
  onCopyMcpConfig,
  libraryTrackCount,
  onExportLibraryIndex,
  appVersion,
}: SettingsViewProps) {
  const { language, locale, setLanguage, t, tp } = useI18n();
  const [geniusKey, setGeniusKey] = useState("");
  const [hasGeniusKey, setHasGeniusKey] = useState(false);
  const [discogsToken, setDiscogsToken] = useState("");
  const [hasDiscogsToken, setHasDiscogsToken] = useState(false);
  const [storageBackendRaw, setStorageBackendRaw] = useState<string | null>(null);
  const storageBackend = storageBackendRaw || t("settings.apiKeys.systemVault");
  const [showGeniusKey, setShowGeniusKey] = useState(false);
  const [showDiscogsToken, setShowDiscogsToken] = useState(false);
  const [showGeniusGuide, setShowGeniusGuide] = useState(false);
  const [showDiscogsGuide, setShowDiscogsGuide] = useState(false);
  const [showMcpGuide, setShowMcpGuide] = useState(false);
  const [mcpConfigFormat, setMcpConfigFormat] = useState<
    "antigravity" | "standard"
  >("antigravity");
  const [showMcpJsonPreview, setShowMcpJsonPreview] = useState(false);
  const [copiedMcpConfig, setCopiedMcpConfig] = useState(false);
  const [isLoadingKeys, setIsLoadingKeys] = useState(false);
  const [isSavingKeys, setIsSavingKeys] = useState(false);
  const [isSavingDiscogs, setIsSavingDiscogs] = useState(false);
  const [ffmpegStatus, setFfmpegStatus] = useState<FfmpegStatus | null>(null);
  const [hoveredProfile, setHoveredProfile] = useState<HardwareProfile | null>(
    null,
  );
  const activeFfmpegStatus: FfmpegStatus | null = depsStatus
    ? {
        available: depsStatus.ffmpeg.available,
        version: depsStatus.ffmpeg.version,
        binaryPath: depsStatus.ffmpeg.binaryPath,
      }
    : ffmpegStatus;
  const hoverTimerRef = useRef<number | null>(null);
  const [saveFeedback, setSaveFeedback] = useState<{
    kind: "success" | "error";
    text: string;
  } | null>(null);
  const {
    volume: audioVolume,
    muted: audioMuted,
    setVolume: setAudioVolume,
    toggleMuted: toggleAudioMuted,
  } = useAudioSettings();
  const isAudioEffectivelyMuted = audioMuted || audioVolume <= 0;
  const effectiveAudioVolume = getEffectiveAudioVolume({
    volume: audioVolume,
    muted: audioMuted,
  });
  const audioVolumePercent = Math.round(effectiveAudioVolume * 100);
  const audioVolumeIconLevel = getAudioVolumeIconLevel({
    volume: audioVolume,
    muted: audioMuted,
  });
  const audioVolumeLabel = formatAudioVolumeLabel(
    {
      volume: audioVolume,
      muted: audioMuted,
    },
    t("audio.muted"),
    language === "fr" ? " " : "",
  );

  useEffect(() => {
    return () => {
      if (hoverTimerRef.current !== null) {
        window.clearTimeout(hoverTimerRef.current);
      }
    };
  }, []);

  useEffect(() => {
    if (!isTauriEnvironment()) return;
    let active = true;
    setIsLoadingKeys(true);

    checkFfmpegStatus()
      .then((status) => {
        if (active) setFfmpegStatus(status);
      })
      .catch(() => {
        if (active) setFfmpegStatus({ available: false });
      });

    getApiKeysSettings()
      .then((settings) => {
        if (!active) return;
        setGeniusKey(settings.geniusApiKey);
        setHasGeniusKey(settings.hasGeniusApiKey);
        setDiscogsToken(settings.discogsToken);
        setHasDiscogsToken(settings.hasDiscogsToken);
        if (settings.storageBackend || settings.envFilePath) {
          setStorageBackendRaw(settings.storageBackend || settings.envFilePath);
        }
      })
      .catch(() => {
        // Ignore initial load error in non-desktop or restricted state
      })
      .finally(() => {
        if (active) setIsLoadingKeys(false);
      });

    return () => {
      active = false;
    };
  }, []);

  const handleProfileMouseEnter = (profile: HardwareProfile) => {
    if (hoverTimerRef.current !== null) {
      window.clearTimeout(hoverTimerRef.current);
    }
    hoverTimerRef.current = window.setTimeout(() => {
      setHoveredProfile(profile);
    }, 200);
  };

  const handleProfileMouseLeave = () => {
    if (hoverTimerRef.current !== null) {
      window.clearTimeout(hoverTimerRef.current);
      hoverTimerRef.current = null;
    }
    setHoveredProfile(null);
  };

  const persistGeniusKey = async (nextValue: string) => {
    if (!isTauriEnvironment()) {
      setSaveFeedback({
        kind: "error",
        text: t("settings.apiKeys.desktopOnly"),
      });
      return;
    }

    setSaveFeedback(null);
    setIsSavingKeys(true);
    try {
      const updated = await saveGeniusApiKey(nextValue);
      setGeniusKey(updated.geniusApiKey);
      setHasGeniusKey(updated.hasGeniusApiKey);
      if (updated.storageBackend || updated.envFilePath) {
        setStorageBackendRaw(updated.storageBackend || updated.envFilePath);
      }
      setSaveFeedback({
        kind: "success",
        text: updated.hasGeniusApiKey
          ? t("settings.apiKeys.geniusSaved")
          : t("settings.apiKeys.geniusDeleted"),
      });
    } catch (err) {
      setSaveFeedback({
        kind: "error",
        text:
          err instanceof Error
            ? err.message
            : t("settings.apiKeys.geniusError"),
      });
    } finally {
      setIsSavingKeys(false);
    }
  };

  const persistDiscogsToken = async (nextValue: string) => {
    if (!isTauriEnvironment()) {
      setSaveFeedback({
        kind: "error",
        text: t("settings.apiKeys.desktopOnly"),
      });
      return;
    }

    setSaveFeedback(null);
    setIsSavingDiscogs(true);
    try {
      const updated = await saveDiscogsToken(nextValue);
      setDiscogsToken(updated.discogsToken);
      setHasDiscogsToken(updated.hasDiscogsToken);
      if (updated.storageBackend || updated.envFilePath) {
        setStorageBackendRaw(updated.storageBackend || updated.envFilePath);
      }
      setSaveFeedback({
        kind: "success",
        text: updated.hasDiscogsToken
          ? t("settings.apiKeys.discogsSaved")
          : t("settings.apiKeys.discogsDeleted"),
      });
    } catch (err) {
      setSaveFeedback({
        kind: "error",
        text:
          err instanceof Error
            ? err.message
            : t("settings.apiKeys.discogsError"),
      });
    } finally {
      setIsSavingDiscogs(false);
    }
  };

  const handleSaveSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    if (isSavingKeys) return;
    void persistGeniusKey(geniusKey.trim());
  };

  const effectiveFormatMode: ExportFormatMode =
    hardwareProfile === "psp" &&
    (formatMode === "passthrough" || formatMode === "aac_256")
      ? "force_mp3"
      : formatMode;

  return (
    <section className="content-surface custom-scrollbar flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto rounded-[24px] p-5">
      {/* Appearance & Pro/DJ Mode Section */}
      <div className="rounded-[20px] border border-[var(--content-border)] bg-[var(--content-card-bg)] p-4">
        <div className="flex items-center gap-2 text-[14px] font-semibold text-primary">
          <Sparkles className="h-4 w-4 text-sky-400" />
          <h3>{t("settings.appearance.title")}</h3>
        </div>

        <div className="mt-3.5 grid gap-3.5 md:grid-cols-2">
          {/* Theme sliding toggle */}
          <div className="flex flex-col gap-1.5">
            <span className="text-[11px] font-semibold uppercase tracking-wider text-muted">
              {t("settings.appearance.theme")}
            </span>
            <div className="relative grid grid-cols-2 rounded-[14px] border border-[var(--content-border)] bg-[var(--content-bg)] p-1">
              <span
                aria-hidden="true"
                className="liquid-glass-active pointer-events-none absolute inset-y-1 left-1 w-[calc(50%-4px)] rounded-[10px] transition-transform duration-200 ease-out"
                style={{
                  transform:
                    theme === "light" ? "translateX(100%)" : "translateX(0%)",
                }}
              />
              <button
                type="button"
                onClick={() => onSelectTheme("dark")}
                className={`relative z-10 flex cursor-pointer items-center justify-center gap-2 whitespace-nowrap rounded-[10px] px-3.5 py-2 text-[12.5px] font-medium transition-colors duration-200 ${
                  theme === "dark"
                    ? "text-primary"
                    : "text-secondary hover:text-primary"
                }`}
              >
                <Moon className="h-4 w-4 text-sky-400" />
                <span>{t("settings.appearance.dark")}</span>
              </button>
              <button
                type="button"
                onClick={() => onSelectTheme("light")}
                className={`relative z-10 flex cursor-pointer items-center justify-center gap-2 whitespace-nowrap rounded-[10px] px-3.5 py-2 text-[12.5px] font-medium transition-colors duration-200 ${
                  theme === "light"
                    ? "text-primary"
                    : "text-secondary hover:text-primary"
                }`}
              >
                <Sun className="h-4 w-4 text-amber-400" />
                <span>{t("settings.appearance.light")}</span>
              </button>
            </div>
          </div>

          {/* Glass density sliding toggle */}
          <div className="flex flex-col gap-1.5">
            <span className="text-[11px] font-semibold uppercase tracking-wider text-muted">
              {t("settings.appearance.glassDensity")}
            </span>
            <div className="relative grid grid-cols-2 rounded-[14px] border border-[var(--content-border)] bg-[var(--content-bg)] p-1">
              <span
                aria-hidden="true"
                className="liquid-glass-active pointer-events-none absolute inset-y-1 left-1 w-[calc(50%-4px)] rounded-[10px] transition-transform duration-200 ease-out"
                style={{
                  transform:
                    glassTint === "tinted"
                      ? "translateX(100%)"
                      : "translateX(0%)",
                }}
              />
              <button
                type="button"
                onClick={() => onSelectGlassTint("clear")}
                className={`relative z-10 flex cursor-pointer items-center justify-center gap-2 whitespace-nowrap rounded-[10px] px-3.5 py-2 text-[12.5px] font-medium transition-colors duration-200 ${
                  glassTint === "clear"
                    ? "text-primary"
                    : "text-secondary hover:text-primary"
                }`}
              >
                <span>{t("topbar.glassClear")}</span>
              </button>
              <button
                type="button"
                onClick={() => onSelectGlassTint("tinted")}
                className={`relative z-10 flex cursor-pointer items-center justify-center gap-2 whitespace-nowrap rounded-[10px] px-3.5 py-2 text-[12.5px] font-medium transition-colors duration-200 ${
                  glassTint === "tinted"
                    ? "text-primary"
                    : "text-secondary hover:text-primary"
                }`}
              >
                <span>{t("topbar.glassTinted")}</span>
              </button>
            </div>
          </div>
        </div>

        {/* Mode Pro / DJ switch */}
        <div className="mt-3.5 flex flex-col gap-1.5 border-t border-[var(--content-divider)] pt-3.5">
          <span className="text-[11px] font-semibold uppercase tracking-wider text-muted">
            {t("settings.appearance.proDjTitle")}
          </span>
          <button
            type="button"
            role="switch"
            aria-checked={proDjMode}
            onClick={() => onToggleProDjMode(!proDjMode)}
            className="flex cursor-pointer items-center justify-between gap-3 rounded-[14px] border border-[var(--content-border)] bg-[var(--content-bg)] px-3.5 py-2.5 text-left transition-colors hover:border-[var(--glass-border-strong)]"
          >
            <div className="min-w-0">
              <p className="text-[12.5px] font-medium text-primary">
                {proDjMode
                  ? t("settings.appearance.proDjOn")
                  : t("settings.appearance.proDjOff")}
              </p>
              <p className="truncate text-[11px] text-secondary">
                {t("settings.appearance.proDjDesc")}
              </p>
            </div>
            <span
              aria-hidden="true"
              className={`relative inline-flex h-6 w-11 shrink-0 items-center rounded-full transition-colors duration-200 ${
                proDjMode
                  ? "bg-[var(--accent-primary)]"
                  : "border border-[var(--content-border)] bg-[var(--glass-pill-bg)]"
              }`}
            >
              <span
                className={`inline-block h-4 w-4 transform rounded-full bg-white shadow-sm transition-transform duration-200 ${
                  proDjMode ? "translate-x-6" : "translate-x-1"
                }`}
              />
            </span>
          </button>
        </div>
      </div>

      {/* Audio & Pre-listening Section (Apple HIG / macOS System Settings) */}
      <div className="rounded-[20px] border border-[var(--content-border)] bg-[var(--content-card-bg)] p-4">
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-2 text-[14px] font-semibold text-primary">
            {audioVolumeIconLevel === "mute" ? (
              <VolumeX className="h-4 w-4 text-muted" />
            ) : audioVolumeIconLevel === "low" ? (
              <Volume1 className="h-4 w-4 text-sky-400" />
            ) : (
              <Volume2 className="h-4 w-4 text-sky-400" />
            )}
            <h3>{t("settings.volume.title")}</h3>
          </div>
          <span
            className={`numeric-tabular min-w-[3.5rem] text-right text-[12px] font-semibold ${
              audioMuted || audioVolumePercent === 0
                ? "text-muted"
                : "text-secondary"
            }`}
          >
            {audioVolumeLabel}
          </span>
        </div>

        <div className="mt-3.5 flex flex-col gap-3">
          {/* Interrupteur Activer / Couper le son (macOS System Settings switch) */}
          <button
            type="button"
            role="switch"
            aria-checked={!isAudioEffectivelyMuted}
            aria-label={
              isAudioEffectivelyMuted
                ? t("audio.unmuteAria")
                : t("audio.muteAria")
            }
            onClick={toggleAudioMuted}
            className="flex cursor-pointer items-center justify-between gap-3 rounded-[14px] border border-[var(--content-border)] bg-[var(--content-bg)] px-3.5 py-2.5 text-left transition-colors hover:border-[var(--glass-border-strong)]"
          >
            <div className="flex min-w-0 items-center gap-2.5">
              <span
                aria-hidden="true"
                className="flex h-8 w-8 shrink-0 items-center justify-center rounded-full border border-[var(--content-border)] bg-[var(--content-card-bg)]"
              >
                {audioVolumeIconLevel === "mute" ? (
                  <VolumeX className="h-4 w-4 text-muted" />
                ) : audioVolumeIconLevel === "low" ? (
                  <Volume1 className="h-4 w-4 text-sky-400" />
                ) : (
                  <Volume2 className="h-4 w-4 text-sky-400" />
                )}
              </span>
              <p className="min-w-0 truncate text-[12.5px] font-medium text-primary">
                {isAudioEffectivelyMuted
                  ? t("settings.volume.mutedState")
                  : t("settings.volume.activeState")}
              </p>
            </div>
            <span
              aria-hidden="true"
              className={`relative inline-flex h-6 w-11 shrink-0 items-center rounded-full transition-colors duration-200 ${
                !isAudioEffectivelyMuted
                  ? "bg-[var(--accent-primary)]"
                  : "border border-[var(--content-border)] bg-[var(--glass-pill-bg)]"
              }`}
            >
              <span
                className={`inline-block h-4 w-4 transform rounded-full bg-white shadow-sm transition-transform duration-200 ${
                  !isAudioEffectivelyMuted ? "translate-x-6" : "translate-x-1"
                }`}
              />
            </span>
          </button>

          {/* Curseur de volume fluide et tactile (0 % à 100 %) */}
          <div className="flex flex-col gap-2 rounded-[14px] border border-[var(--content-border)] bg-[var(--content-bg)] px-3.5 py-3">
            <div className="flex items-center justify-between gap-2">
              <label
                htmlFor="prelisten-volume-slider"
                className="text-[11px] font-semibold uppercase tracking-wider text-muted"
              >
                {t("settings.volume.title")}
              </label>
              <span className="text-[11px] text-secondary">
                {t("settings.volume.defaultHint")}
              </span>
            </div>

            <div className="flex items-center gap-3">
              <button
                type="button"
                onClick={toggleAudioMuted}
                aria-label={
                  audioMuted ? t("audio.unmuteAria") : t("audio.muteAria")
                }
                title={
                  audioMuted ? t("audio.unmuteAria") : t("audio.muteAria")
                }
                className="flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-full text-secondary transition-transform duration-150 hover:bg-[var(--content-card-hover)] hover:text-primary active:scale-95"
              >
                {audioVolumeIconLevel === "mute" ? (
                  <VolumeX className="h-4 w-4 text-muted" />
                ) : audioVolumeIconLevel === "low" ? (
                  <Volume1 className="h-4 w-4 text-sky-400" />
                ) : (
                  <Volume2 className="h-4 w-4 text-sky-400" />
                )}
              </button>

              <input
                id="prelisten-volume-slider"
                type="range"
                min={0}
                max={100}
                step={1}
                value={audioVolumePercent}
                onChange={(e) => setAudioVolume(Number(e.target.value) / 100)}
                aria-label={t("settings.volume.title")}
                aria-valuemin={0}
                aria-valuemax={100}
                aria-valuenow={audioVolumePercent}
                aria-valuetext={audioVolumeLabel}
                style={
                  { "--slider-fill": `${audioVolumePercent}%` } as CSSProperties
                }
                className={`apple-volume-slider min-w-0 flex-1 cursor-pointer ${
                  audioMuted ? "opacity-55" : ""
                }`}
              />

              <button
                type="button"
                onClick={() => setAudioVolume(1)}
                aria-label={t("settings.volume.maxAria")}
                title={t("settings.volume.maxTitle")}
                className="flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-full text-secondary transition-transform duration-150 hover:bg-[var(--content-card-hover)] hover:text-primary active:scale-95"
              >
                <Volume2 className="h-4 w-4" />
              </button>
            </div>
          </div>
        </div>
      </div>

      {/* Language Section (Apple HIG / macOS System Settings) */}
      <div className="rounded-[20px] border border-[var(--content-border)] bg-[var(--content-card-bg)] p-4">
        <div className="flex items-center gap-2 text-[14px] font-semibold text-primary">
          <Globe className="h-4 w-4 text-sky-400" />
          <h3>{t("settings.language.title")}</h3>
        </div>

        <div
          role="group"
          aria-label={t("settings.language.ariaLabel")}
          className="relative mt-3 grid grid-cols-2 rounded-[14px] border border-[var(--content-border)] bg-[var(--content-bg)] p-1"
        >
          <span
            aria-hidden="true"
            className="liquid-glass-active pointer-events-none absolute inset-y-1 left-1 w-[calc(50%-4px)] rounded-[10px] transition-transform duration-200 ease-out"
            style={{
              transform:
                language === "en" ? "translateX(100%)" : "translateX(0%)",
            }}
          />
          <button
            type="button"
            aria-pressed={language === "fr"}
            onClick={() => setLanguage("fr")}
            className={`relative z-10 flex cursor-pointer items-center justify-center whitespace-nowrap rounded-[10px] px-3.5 py-2 text-[12.5px] font-medium transition-colors duration-200 active:scale-[0.98] ${
              language === "fr"
                ? "text-primary"
                : "text-secondary hover:text-primary"
            }`}
          >
            <span>Français</span>
          </button>
          <button
            type="button"
            aria-pressed={language === "en"}
            onClick={() => setLanguage("en")}
            className={`relative z-10 flex cursor-pointer items-center justify-center whitespace-nowrap rounded-[10px] px-3.5 py-2 text-[12.5px] font-medium transition-colors duration-200 active:scale-[0.98] ${
              language === "en"
                ? "text-primary"
                : "text-secondary hover:text-primary"
            }`}
          >
            <span>English</span>
          </button>
        </div>
      </div>

      {/* Export Architecture Section */}
      <div className="rounded-[20px] border border-[var(--content-border)] bg-[var(--content-card-bg)] p-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2 text-[14px] font-semibold text-primary">
            <ShieldCheck className="text-semantic-success h-4 w-4" />
            <h3>{t("settings.export.title")}</h3>
          </div>
          <div className="flex min-w-0 max-w-full flex-wrap items-center gap-1.5">
            <button
              type="button"
              onClick={onOpenExportFolder}
              title={t("settings.export.openDirTitle", { path: exportDirPath })}
              className="text-semantic-info max-w-[260px] cursor-pointer truncate rounded-md border border-[var(--content-border)] bg-[var(--content-bg)] px-2 py-0.5 font-mono text-[11px] transition-colors hover:border-sky-400/50 hover:bg-[var(--content-card-hover)] sm:max-w-[340px]"
            >
              {exportDirPath}
            </button>
            <button
              type="button"
              onClick={onPickExportDir}
              title={t("settings.export.pickDirTitle")}
              className="liquid-glass-pill flex shrink-0 cursor-pointer items-center gap-1 whitespace-nowrap rounded-full px-2.5 py-1 text-[11px] font-medium text-primary"
            >
              <FolderOpen className="h-3 w-3 text-sky-400" />
              <span>{t("settings.export.changeDir")}</span>
            </button>
            {isCustomExportDir && (
              <button
                type="button"
                onClick={onResetExportDir}
                title={t("settings.export.resetDirTitle")}
                className="flex shrink-0 cursor-pointer items-center gap-1 whitespace-nowrap rounded-full border border-[var(--content-border)] bg-[var(--content-bg)] px-2.5 py-1 text-[11px] font-medium text-secondary transition-colors hover:bg-[var(--content-card-hover)] hover:text-primary"
              >
                <RotateCcw className="h-3 w-3" />
                <span>{t("settings.export.defaultDir")}</span>
              </button>
            )}
          </div>
        </div>

        <div className="mt-3 grid gap-2.5 md:grid-cols-2">
          <button
            type="button"
            onClick={() => onSelectExportMode("dynamic")}
            className={`flex cursor-pointer flex-col items-start rounded-[14px] px-3.5 py-3 text-left transition-all ${
              exportMode === "dynamic"
                ? "liquid-glass-active"
                : "border border-[var(--content-border)] hover:bg-[var(--content-card-hover)]"
            }`}
          >
            <div className="flex items-center gap-2 text-[12.5px] font-semibold text-primary">
              <FolderTree className="h-3.5 w-3.5 text-sky-400" />
              <span>{t("common.exportDynamic")}</span>
            </div>
            <p className="mt-1 font-mono text-[11px] text-secondary">
              {t("settings.export.dynamicExample")}
            </p>
          </button>

          <button
            type="button"
            onClick={() => onSelectExportMode("flat")}
            className={`flex cursor-pointer flex-col items-start rounded-[14px] px-3.5 py-3 text-left transition-all ${
              exportMode === "flat"
                ? "liquid-glass-active"
                : "border border-[var(--content-border)] hover:bg-[var(--content-card-hover)]"
            }`}
          >
            <div className="flex items-center gap-2 text-[12.5px] font-semibold text-primary">
              <Layers className="h-3.5 w-3.5 text-indigo-400" />
              <span>{t("common.exportFlat")}</span>
            </div>
            <p className="mt-1 font-mono text-[11px] text-secondary">
              {t("settings.export.flatExample")}
            </p>
          </button>
        </div>
      </div>

      {/* Hardware Profile & FFmpeg Audio Mode Section */}
      <div className="rounded-[20px] border border-[var(--content-border)] bg-[var(--content-card-bg)] p-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2 text-[14px] font-semibold text-primary">
            <Cpu className="h-4 w-4 text-sky-400" />
            <h3>{t("settings.hardware.title")}</h3>
          </div>
          {activeFfmpegStatus && (
            <span
              title={
                activeFfmpegStatus.version ??
                t("settings.hardware.ffmpegMissingTooltip")
              }
              className={`rounded-full border px-2.5 py-0.5 text-[10.5px] font-semibold ${
                activeFfmpegStatus.available ? "badge-success" : "badge-warning"
              }`}
            >
              {activeFfmpegStatus.available
                ? t("settings.hardware.ffmpegReady")
                : t("settings.hardware.ffmpegMissing")}
            </span>
          )}
        </div>

        {/* 3 Minimalist Hardware Profile Cards with 200ms Liquid Glass Tooltip */}
        <div className="mt-3 grid gap-2.5 md:grid-cols-3">
          {PROFILE_ORDER.map((profileId) => {
            const isSelected = hardwareProfile === profileId;
            const info = HARDWARE_PROFILE_INFO[profileId];
            const showTooltip = hoveredProfile === profileId;

            return (
              <div
                key={profileId}
                className="relative"
                onMouseEnter={() => handleProfileMouseEnter(profileId)}
                onMouseLeave={handleProfileMouseLeave}
              >
                {showTooltip && (
                  <div
                    role="tooltip"
                    className="modal-surface pointer-events-none absolute bottom-full left-1/2 z-40 mb-2 w-64 -translate-x-1/2 rounded-[16px] p-3.5 text-left"
                  >
                    <p className="text-[12px] font-semibold text-primary">
                      {t(info.titleKey)}
                    </p>
                    <ul className="mt-1.5 space-y-1 text-[11px] leading-snug text-secondary">
                      {info.bulletKeys.map((bulletKey) => (
                        <li key={bulletKey} className="flex items-start gap-1.5">
                          <span className="text-semantic-info mt-0.5">•</span>
                          <span>{t(bulletKey)}</span>
                        </li>
                      ))}
                    </ul>
                  </div>
                )}

                <button
                  type="button"
                  onClick={() => onSelectHardwareProfile(profileId)}
                  className={`flex w-full cursor-pointer items-center justify-center gap-2.5 rounded-[14px] px-4 py-3 text-[13px] font-semibold transition-all ${
                    isSelected
                      ? "liquid-glass-active text-primary"
                      : "border border-[var(--content-border)] text-secondary hover:bg-[var(--content-card-hover)] hover:text-primary"
                  }`}
                >
                  <HardwareProfileIcon
                    profile={profileId}
                    className={`h-[18px] w-[18px] shrink-0 ${
                      isSelected ? "text-semantic-info" : "text-muted"
                    }`}
                  />
                  <span>{HARDWARE_PROFILE_LABELS[profileId]}</span>
                </button>
              </div>
            );
          })}
        </div>

        {/* Format Audio Selector (5 formats: Original, MP3 320k/192k/128k, AAC 256k M4A) */}
        <div className="mt-3 flex flex-col gap-2 border-t border-[var(--content-divider)] pt-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <span className="text-[11px] font-semibold uppercase tracking-wider text-muted">
              {t("settings.hardware.audioFormat")}
            </span>
            <div
              role="group"
              aria-label={t("settings.hardware.audioFormatAria")}
              className="flex flex-wrap items-center gap-1 rounded-[14px] border border-[var(--content-border)] bg-[var(--content-bg)] p-1"
            >
              {AUDIO_FORMAT_OPTIONS.map((option) => {
                const isDisabledForProfile =
                  hardwareProfile === "psp" && !option.pspSupported;
                const isSelected = effectiveFormatMode === option.id;
                const button = (
                  <button
                    type="button"
                    disabled={isDisabledForProfile}
                    onClick={() => onSelectFormatMode(option.id)}
                    title={
                      isDisabledForProfile ? undefined : t(option.titleKey)
                    }
                    aria-describedby={
                      isDisabledForProfile
                        ? `format-disabled-tooltip-${option.id}`
                        : undefined
                    }
                    className={`whitespace-nowrap rounded-[10px] px-3 py-1.5 text-[11.5px] font-medium transition-all ${
                      isDisabledForProfile
                        ? "pointer-events-none cursor-not-allowed opacity-40"
                        : "cursor-pointer"
                    } ${
                      isSelected
                        ? "liquid-glass-active text-primary"
                        : "text-secondary hover:text-primary"
                    }`}
                  >
                    {t(option.labelKey)}
                  </button>
                );

                if (isDisabledForProfile) {
                  return (
                    <span
                      key={option.id}
                      tabIndex={0}
                      className="group relative inline-flex cursor-not-allowed rounded-[10px] focus:outline-none focus-visible:ring-1 focus-visible:ring-sky-400/60"
                    >
                      {button}
                      <span
                        id={`format-disabled-tooltip-${option.id}`}
                        role="tooltip"
                        className="modal-surface pointer-events-none absolute bottom-full left-1/2 z-40 mb-2 w-max max-w-[220px] -translate-x-1/2 rounded-[10px] px-2.5 py-1.5 text-center text-[11px] font-medium leading-snug text-primary opacity-0 transition-opacity duration-150 group-hover:opacity-100 group-focus-visible:opacity-100"
                      >
                        {t("settings.hardware.pspIncompatible")}
                      </span>
                    </span>
                  );
                }

                return (
                  <span key={option.id} className="inline-flex">
                    {button}
                  </span>
                );
              })}
            </div>
          </div>
        </div>

        {/* Pro / DJ Audio Options: Normalization & Musical Key Notation */}
        {proDjMode && (
          <>
            {/* Audio Normalization Selector: Off / ReplayGain (Tags) / Loudnorm (LUFS) */}
            <div className="mt-3 flex flex-col gap-2 border-t border-[var(--content-divider)] pt-3">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex flex-wrap items-baseline gap-x-2 gap-y-0.5">
                  <span className="text-[11px] font-semibold uppercase tracking-wider text-muted">
                    {t("settings.hardware.normalization")}
                  </span>
                  <span className="text-[11px] text-secondary">
                    {t("settings.hardware.normalizationHint")}
                  </span>
                </div>

                <div
                  role="group"
                  aria-label={t("settings.hardware.normalizationAria")}
                  className="flex flex-wrap items-center gap-1 rounded-full border border-[var(--content-border)] bg-[var(--content-bg)] p-0.5"
                >
                  {NORMALIZATION_OPTIONS.map((option) => {
                    const isSelected = normalizationMode === option.id;
                    return (
                      <button
                        key={option.id}
                        type="button"
                        onClick={() => onSelectNormalizationMode(option.id)}
                        title={t(option.titleKey)}
                        className={`cursor-pointer whitespace-nowrap rounded-full px-3 py-1.5 text-[11.5px] font-medium transition-all ${
                          isSelected
                            ? "liquid-glass-active text-primary"
                            : "text-secondary hover:text-primary"
                        }`}
                      >
                        {t(option.labelKey)}
                      </button>
                    );
                  })}
                </div>
              </div>

              {activeFfmpegStatus &&
                !activeFfmpegStatus.available &&
                normalizationMode !== "off" && (
                  <p className="text-semantic-warning text-[11px] font-medium">
                    {t("settings.hardware.ffmpegRequiredNorm")}
                  </p>
                )}
            </div>

            {/* Musical Key Notation Preference: Camelot (8A) vs Classic (Am) */}
            <div className="mt-3 flex flex-wrap items-center justify-between gap-2 border-t border-[var(--content-divider)] pt-3">
              <div className="flex flex-wrap items-baseline gap-x-2 gap-y-0.5">
                <span className="text-[11px] font-semibold uppercase tracking-wider text-muted">
                  {t("settings.hardware.keyNotation")}
                </span>
                <span className="text-[11px] text-secondary">
                  {t("settings.hardware.keyNotationHint")}
                </span>
              </div>
              <div className="relative grid grid-cols-2 rounded-full border border-[var(--content-border)] bg-[var(--content-bg)] p-0.5">
                <span
                  aria-hidden="true"
                  className="liquid-glass-active pointer-events-none absolute inset-y-0.5 left-0.5 w-[calc(50%-2px)] rounded-full transition-transform duration-200 ease-out"
                  style={{
                    transform:
                      keyFormat === "classic"
                        ? "translateX(100%)"
                        : "translateX(0%)",
                  }}
                />
                <button
                  type="button"
                  onClick={() => onSelectKeyFormat("camelot")}
                  title={t("settings.hardware.keyCamelotTitle")}
                  className={`relative z-10 cursor-pointer whitespace-nowrap rounded-full px-3 py-1.5 text-[11.5px] font-medium transition-colors duration-200 ${
                    keyFormat === "camelot"
                      ? "text-primary"
                      : "text-secondary hover:text-primary"
                  }`}
                >
                  {t("settings.hardware.keyCamelot")}
                </button>
                <button
                  type="button"
                  onClick={() => onSelectKeyFormat("classic")}
                  title={t("settings.hardware.keyClassicTitle")}
                  className={`relative z-10 cursor-pointer whitespace-nowrap rounded-full px-3 py-1.5 text-[11.5px] font-medium transition-colors duration-200 ${
                    keyFormat === "classic"
                      ? "text-primary"
                      : "text-secondary hover:text-primary"
                  }`}
                >
                  {t("settings.hardware.keyClassic")}
                </button>
              </div>
            </div>
          </>
        )}
      </div>

      {/* Essential Components Section (Minimalist: 2 clean rows — FFmpeg & yt-dlp) */}
      <div className="rounded-[20px] border border-[var(--content-border)] bg-[var(--content-card-bg)] p-4">
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-2 text-[14px] font-semibold text-primary">
            <Wrench className="text-semantic-info h-4 w-4" />
            <h3>{t("settings.deps.title")}</h3>
          </div>
          <button
            type="button"
            disabled={isCheckingDepsUpdates || !isTauriEnvironment()}
            onClick={onCheckDepsUpdates}
            title={t("settings.deps.checkUpdatesTitle")}
            aria-label={t("settings.deps.checkUpdatesTitle")}
            className="liquid-glass-pill inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-2.5 py-1 text-[11px] font-medium text-secondary hover:text-primary disabled:cursor-not-allowed disabled:opacity-50"
          >
            <RefreshCw
              className={`h-3 w-3 ${isCheckingDepsUpdates ? "animate-spin" : ""}`}
            />
            <span>{t("settings.deps.check")}</span>
          </button>
        </div>

        <div className="mt-3 divide-y divide-[var(--content-divider)]">
          {ESSENTIAL_TOOLS_META.map(({ tool, label, subtitleKey }) => {
            const status: BinaryDependencyStatus | undefined =
              tool === "ffmpeg" ? depsStatus?.ffmpeg : depsStatus?.ytdlp;
            const updateInfo =
              tool === "ffmpeg" ? depsUpdates?.ffmpeg : depsUpdates?.ytdlp;
            const isBusy = Boolean(installingTools[tool]);
            const progress = depsProgress[tool];
            const showProgress =
              isBusy && progress && progress.stage !== "error";

            const source = status?.source ?? "missing";
            const versionSuffix = status?.version ? ` · v${status.version}` : "";
            const badgeText =
              source === "managed"
                ? `${t("deps.sourceManaged")}${versionSuffix}`
                : source === "system"
                  ? `${t("deps.sourceSystem")}${versionSuffix}`
                  : t("deps.sourceMissing");
            const badgeClass =
              source === "managed"
                ? "badge-success"
                : source === "system"
                  ? "badge-info"
                  : "badge-warning";

            const versionComparison = isRemoteVersionStrictlyNewer(
              status?.version,
              updateInfo?.latestVersion,
            );
            const hasUpdate =
              source !== "missing" &&
              (versionComparison !== null
                ? versionComparison
                : Boolean(updateInfo?.updateAvailable));

            return (
              <div
                key={tool}
                className="flex flex-col gap-2 py-2.5 first:pt-0 last:pb-0"
              >
                <div className="flex flex-wrap items-center justify-between gap-2.5">
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="text-[13px] font-semibold text-primary">
                        {label}
                      </span>
                      <span
                        title={status?.binaryPath ?? undefined}
                        className={`rounded-full border px-2.5 py-0.5 text-[10.5px] font-semibold ${badgeClass}`}
                      >
                        {badgeText}
                      </span>
                    </div>
                    <p className="mt-0.5 text-[11.5px] leading-snug text-secondary">
                      {t(subtitleKey)}
                    </p>
                  </div>

                  <div className="flex shrink-0 items-center gap-1.5">
                    {isBusy ? (
                      <button
                        type="button"
                        disabled
                        className="liquid-glass-pill inline-flex cursor-wait items-center gap-1.5 whitespace-nowrap rounded-full px-3 py-1 text-[11.5px] font-medium text-primary opacity-70"
                      >
                        <Loader2 className="h-3 w-3 animate-spin" />
                        <span>
                          {progress
                            ? `${progress.percent}%`
                            : t("settings.deps.inProgress")}
                        </span>
                      </button>
                    ) : source === "missing" ? (
                      <button
                        type="button"
                        disabled={!isTauriEnvironment()}
                        onClick={() => onInstallDependency(tool)}
                        className="liquid-glass-primary inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3 py-1 text-[11.5px] font-semibold disabled:cursor-not-allowed disabled:opacity-55"
                      >
                        <Download className="h-3 w-3" />
                        <span>{t("common.install")}</span>
                      </button>
                    ) : hasUpdate ? (
                      <button
                        type="button"
                        disabled={!isTauriEnvironment()}
                        onClick={() => onInstallDependency(tool)}
                        title={
                          updateInfo?.latestVersion
                            ? t("settings.deps.updateTo", {
                                version: updateInfo.latestVersion,
                              })
                            : t("settings.deps.update")
                        }
                        className="liquid-glass-primary inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3 py-1 text-[11.5px] font-semibold disabled:cursor-not-allowed disabled:opacity-55"
                      >
                        <RefreshCw className="h-3 w-3" />
                        <span>
                          {t("settings.deps.update")}
                          {updateInfo?.latestVersion
                            ? ` · v${updateInfo.latestVersion}`
                            : ""}
                        </span>
                      </button>
                    ) : (
                      <span
                        title={
                          updateInfo?.latestVersion
                            ? t("settings.deps.latestChecked", {
                                version: updateInfo.latestVersion,
                              })
                            : t("settings.deps.noUpdate")
                        }
                        className="badge-success inline-flex items-center gap-1 whitespace-nowrap rounded-full border px-2.5 py-1 text-[11px] font-semibold"
                      >
                        <Check className="h-3 w-3" />
                        <span>{t("settings.deps.upToDate")}</span>
                      </span>
                    )}

                    {source === "managed" && !isBusy && (
                      <button
                        type="button"
                        disabled={!isTauriEnvironment()}
                        onClick={() => onRemoveManagedDependency(tool)}
                        title={t("settings.deps.removeManagedTitle")}
                        aria-label={t("settings.deps.removeManagedAria", {
                          label,
                        })}
                        className="liquid-glass-pill inline-flex h-7 w-7 cursor-pointer items-center justify-center rounded-full text-muted transition-colors hover:text-rose-400 disabled:cursor-not-allowed disabled:opacity-45"
                      >
                        <Trash2 className="h-3.5 w-3.5" />
                      </button>
                    )}
                  </div>
                </div>

                {showProgress && (
                  <div className="flex items-center gap-2.5">
                    <div className="h-1 flex-1 overflow-hidden rounded-full bg-[var(--content-bg)]">
                      <div
                        className="h-full rounded-full bg-[var(--accent-primary)] transition-all duration-200"
                        style={{
                          width: `${Math.max(4, Math.min(100, progress.percent))}%`,
                        }}
                      />
                    </div>
                    <span className="shrink-0 text-[10.5px] text-muted">
                      {progress.message}
                    </span>
                  </div>
                )}
              </div>
            );
          })}
        </div>

        {depsError && (
          <div className="badge-danger mt-2.5 rounded-[12px] border px-3 py-2 text-[11.5px]">
            {depsError}
          </div>
        )}
      </div>

      {/* API Keys & Lyrics Section (Clean & Minimalist) */}
      <form
        onSubmit={handleSaveSubmit}
        className="rounded-[20px] border border-[var(--content-border)] bg-[var(--content-card-bg)] p-4"
      >
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2 text-[14px] font-semibold text-primary">
            <KeyRound className="text-semantic-warning h-4 w-4" />
            <h3>{t("settings.apiKeys.title")}</h3>
          </div>
          <span
            className={`rounded-full border px-2.5 py-0.5 text-[10.5px] font-semibold ${
              hasGeniusKey
                ? "badge-success"
                : "border-[var(--content-border)] bg-[var(--content-bg)] text-muted"
            }`}
          >
            {hasGeniusKey
              ? t("settings.apiKeys.savedBadge")
              : t("common.optional")}
          </span>
        </div>

        <div className="mt-3.5 flex flex-col gap-2">
          <label
            htmlFor="genius-api-key-input"
            className="text-[11px] font-semibold uppercase tracking-wider text-muted"
          >
            GENIUS_API_KEY
          </label>

          <div className="flex flex-wrap items-center gap-2">
            <div className="relative flex min-w-[220px] flex-1 items-center">
              <input
                id="genius-api-key-input"
                type={showGeniusKey ? "text" : "password"}
                autoComplete="off"
                spellCheck={false}
                disabled={isLoadingKeys || isSavingKeys}
                value={geniusKey}
                onChange={(e) => {
                  setSaveFeedback(null);
                  setGeniusKey(e.target.value);
                }}
                placeholder={t("settings.apiKeys.geniusPlaceholder")}
                className="w-full rounded-[12px] border border-[var(--content-border)] bg-[var(--content-bg)] py-2 pl-3.5 pr-10 text-[12.5px] text-primary placeholder:text-muted focus:border-sky-400/60 focus:outline-none disabled:opacity-60"
              />
              <button
                type="button"
                onClick={() => setShowGeniusKey((prev) => !prev)}
                aria-label={
                  showGeniusKey
                    ? t("settings.apiKeys.hideGeniusAria")
                    : t("settings.apiKeys.showGeniusAria")
                }
                title={showGeniusKey ? t("common.hide") : t("common.show")}
                className="absolute right-2.5 flex h-7 w-7 cursor-pointer items-center justify-center rounded-full text-muted transition-colors hover:text-primary"
              >
                {showGeniusKey ? (
                  <EyeOff className="h-4 w-4" />
                ) : (
                  <Eye className="h-4 w-4" />
                )}
              </button>
            </div>

            <button
              type="submit"
              disabled={isLoadingKeys || isSavingKeys}
              className="liquid-glass-primary flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-4 py-2 text-[12px] font-semibold disabled:cursor-not-allowed disabled:opacity-55"
            >
              {isSavingKeys ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <Check className="h-3.5 w-3.5" />
              )}
              <span>{hasGeniusKey ? t("common.modify") : t("common.save")}</span>
            </button>

            {(hasGeniusKey || geniusKey.trim().length > 0) && (
              <button
                type="button"
                disabled={isLoadingKeys || isSavingKeys}
                onClick={() => void persistGeniusKey("")}
                className="liquid-glass-pill flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3.5 py-2 text-[12px] font-medium text-secondary hover:text-rose-400 disabled:cursor-not-allowed disabled:opacity-50"
              >
                <Trash2 className="h-3.5 w-3.5" />
                <span>{t("common.delete")}</span>
              </button>
            )}
          </div>

          <div className="pt-0.5">
            <button
              type="button"
              onClick={() => setShowGeniusGuide((prev) => !prev)}
              aria-expanded={showGeniusGuide}
              className="text-semantic-info inline-flex cursor-pointer items-center gap-1.5 text-[11.5px] font-medium hover:underline"
            >
              <HelpCircle className="h-3.5 w-3.5" />
              <span>{t("settings.apiKeys.geniusGuideToggle")}</span>
              <ChevronDown
                className={`h-3.5 w-3.5 transition-transform ${
                  showGeniusGuide ? "rotate-180" : ""
                }`}
              />
            </button>

            {showGeniusGuide && (
              <div className="animate-hig-collapse mt-2 space-y-1.5 rounded-[12px] border border-[var(--content-border)] bg-[var(--content-bg)] px-3.5 py-2.5 text-[11.5px] leading-relaxed text-secondary">
                <p>
                  {t("settings.apiKeys.geniusGuideIntroBefore")}
                  <code className="text-primary">SYLT</code> +{" "}
                  <code className="text-primary">.lrc</code>
                  {t("settings.apiKeys.geniusGuideIntroMid")}
                  <code className="text-primary">Instrumental</code>
                  {t("settings.apiKeys.geniusGuideIntroAfter")}
                  <strong className="text-primary">{storageBackend}</strong>.
                </p>
                <ol className="list-inside list-decimal space-y-1">
                  <li>
                    {t("settings.apiKeys.geniusGuideStep1Before")}
                    <code className="text-primary">genius.com/api-clients</code>
                    {t("settings.apiKeys.geniusGuideStep1After")}
                  </li>
                  <li>
                    {t("settings.apiKeys.geniusGuideStep2Before")}
                    <strong className="text-primary">New API Client</strong>
                    {t("settings.apiKeys.geniusGuideStep2Mid")}
                    <code className="text-primary">http://localhost</code>
                    {t("settings.apiKeys.geniusGuideStep2After")}
                  </li>
                  <li>
                    {t("settings.apiKeys.geniusGuideStep3Before")}
                    <strong className="text-primary">
                      Generate Access Token
                    </strong>
                    {t("settings.apiKeys.geniusGuideStep3After")}
                  </li>
                </ol>
              </div>
            )}
          </div>

          {/* DISCOGS_TOKEN */}
          <div className="mt-3 flex flex-col gap-2 border-t border-[var(--content-divider)] pt-3.5">
            <div className="flex items-center justify-between gap-2">
              <label
                htmlFor="discogs-token-input"
                className="text-[11px] font-semibold uppercase tracking-wider text-muted"
              >
                DISCOGS_TOKEN
              </label>
              <span
                className={`rounded-full border px-2.5 py-0.5 text-[10.5px] font-semibold ${
                  hasDiscogsToken
                    ? "badge-success"
                    : "border-[var(--content-border)] bg-[var(--content-bg)] text-muted"
                }`}
              >
                {hasDiscogsToken
                  ? t("settings.apiKeys.savedBadge")
                  : t("common.optional")}
              </span>
            </div>

            <div className="flex flex-wrap items-center gap-2">
              <div className="relative flex min-w-[220px] flex-1 items-center">
                <input
                  id="discogs-token-input"
                  type={showDiscogsToken ? "text" : "password"}
                  autoComplete="off"
                  spellCheck={false}
                  disabled={isLoadingKeys || isSavingDiscogs}
                  value={discogsToken}
                  onChange={(e) => {
                    setSaveFeedback(null);
                    setDiscogsToken(e.target.value);
                  }}
                  placeholder={t("settings.apiKeys.discogsPlaceholder")}
                  className="w-full rounded-[12px] border border-[var(--content-border)] bg-[var(--content-bg)] py-2 pl-3.5 pr-10 text-[12.5px] text-primary placeholder:text-muted focus:border-sky-400/60 focus:outline-none disabled:opacity-60"
                />
                <button
                  type="button"
                  onClick={() => setShowDiscogsToken((prev) => !prev)}
                  aria-label={
                    showDiscogsToken
                      ? t("settings.apiKeys.hideDiscogsAria")
                      : t("settings.apiKeys.showDiscogsAria")
                  }
                  title={showDiscogsToken ? t("common.hide") : t("common.show")}
                  className="absolute right-2.5 flex h-7 w-7 cursor-pointer items-center justify-center rounded-full text-muted transition-colors hover:text-primary"
                >
                  {showDiscogsToken ? (
                    <EyeOff className="h-4 w-4" />
                  ) : (
                    <Eye className="h-4 w-4" />
                  )}
                </button>
              </div>

              <button
                type="button"
                disabled={isLoadingKeys || isSavingDiscogs}
                onClick={() => void persistDiscogsToken(discogsToken.trim())}
                className="liquid-glass-primary flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-4 py-2 text-[12px] font-semibold disabled:cursor-not-allowed disabled:opacity-55"
              >
                {isSavingDiscogs ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                ) : (
                  <Check className="h-3.5 w-3.5" />
                )}
                <span>
                  {hasDiscogsToken ? t("common.modify") : t("common.save")}
                </span>
              </button>

              {(hasDiscogsToken || discogsToken.trim().length > 0) && (
                <button
                  type="button"
                  disabled={isLoadingKeys || isSavingDiscogs}
                  onClick={() => void persistDiscogsToken("")}
                  className="liquid-glass-pill flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3.5 py-2 text-[12px] font-medium text-secondary hover:text-rose-400 disabled:cursor-not-allowed disabled:opacity-50"
                >
                  <Trash2 className="h-3.5 w-3.5" />
                  <span>{t("common.delete")}</span>
                </button>
              )}
            </div>

            <div className="pt-0.5">
              <button
                type="button"
                onClick={() => setShowDiscogsGuide((prev) => !prev)}
                aria-expanded={showDiscogsGuide}
                className="text-semantic-info inline-flex cursor-pointer items-center gap-1.5 text-[11.5px] font-medium hover:underline"
              >
                <HelpCircle className="h-3.5 w-3.5" />
                <span>{t("settings.apiKeys.discogsGuideToggle")}</span>
                <ChevronDown
                  className={`h-3.5 w-3.5 transition-transform ${
                    showDiscogsGuide ? "rotate-180" : ""
                  }`}
                />
              </button>

              {showDiscogsGuide && (
                <div className="animate-hig-collapse mt-2 space-y-1.5 rounded-[12px] border border-[var(--content-border)] bg-[var(--content-bg)] px-3.5 py-2.5 text-[11.5px] leading-relaxed text-secondary">
                  <p>
                    {t("settings.apiKeys.discogsGuideIntroBefore")}
                    <strong className="text-primary">{storageBackend}</strong>
                    {t("settings.apiKeys.discogsGuideIntroAfter")}
                  </p>
                  <ol className="list-inside list-decimal space-y-1">
                    <li>
                      {t("settings.apiKeys.geniusGuideStep1Before")}
                      <code className="text-primary">
                        discogs.com/settings/developers
                      </code>
                      {t("settings.apiKeys.geniusGuideStep1After")}
                    </li>
                    <li>
                      {t("settings.apiKeys.discogsGuideStep2Before")}
                      <strong className="text-primary">
                        Generate new token
                      </strong>
                      .
                    </li>
                    <li>
                      {t("settings.apiKeys.discogsGuideStep3Before")}
                      <em>Personal Access Token</em>
                      {t("settings.apiKeys.discogsGuideStep3After")}
                    </li>
                  </ol>
                </div>
              )}
            </div>
          </div>
        </div>

        {saveFeedback && (
          <div
            className={`mt-3 rounded-[12px] border px-3.5 py-2 text-[12px] ${
              saveFeedback.kind === "success" ? "badge-success" : "badge-danger"
            }`}
          >
            {saveFeedback.text}
          </div>
        )}
      </form>

      {/* AI Assistant Section (LM Studio local & BYOK keyring) — Independent from Pro/DJ Mode */}
      <AiAssistantCard storageBackend={storageBackend} />

      {/* Developer & MCP (Pro) Section — Independent from Pro/DJ Mode */}
      {(() => {
        const mcpActive = Boolean(mcpStatus?.active);
        const mcpPort = mcpStatus?.port ?? 47832;
        const mcpClients = mcpStatus?.clients ?? [];
        const antigravitySnippet =
          mcpStatus?.configSnippet ??
          JSON.stringify(
            {
              mcpServers: {
                tagcrate: {
                  serverUrl: `http://127.0.0.1:${mcpPort}/mcp`,
                },
              },
            },
            null,
            2,
          );
        const standardSnippet =
          mcpStatus?.standardConfigSnippet ??
          JSON.stringify(
            {
              mcpServers: {
                tagcrate: {
                  url: `http://127.0.0.1:${mcpPort}/mcp`,
                },
              },
            },
            null,
            2,
          );
        const mcpSnippet =
          mcpConfigFormat === "antigravity"
            ? antigravitySnippet
            : standardSnippet;
        const formatConnectedTime = (epochMs: number) =>
          new Date(epochMs).toLocaleTimeString(locale, {
            hour: "2-digit",
            minute: "2-digit",
          });

        return (
          <div className="rounded-[20px] border border-[var(--content-border)] bg-[var(--content-card-bg)] p-4">
            <div className="flex flex-wrap items-start justify-between gap-2">
              <div className="min-w-0">
                <div className="flex items-center gap-2 text-[14px] font-semibold tracking-[-0.02em] text-primary">
                  <Terminal className="text-semantic-accent h-4 w-4 shrink-0" />
                  <h3>{t("settings.mcp.title")}</h3>
                </div>
                <p className="mt-0.5 text-[11.5px] leading-snug text-secondary">
                  {t("settings.mcp.subtitle")}
                </p>
              </div>

              <span
                className={`numeric-tabular inline-flex items-center gap-1.5 whitespace-nowrap rounded-full border px-2.5 py-0.5 text-[10.5px] font-semibold ${
                  mcpActive
                    ? "badge-success"
                    : "border-[var(--content-border)] bg-[var(--content-bg)] text-muted"
                }`}
              >
                <span
                  aria-hidden="true"
                  className={`h-1.5 w-1.5 rounded-full ${
                    mcpActive ? "bg-emerald-400" : "bg-current opacity-50"
                  }`}
                />
                <span>
                  {mcpActive
                    ? t("settings.mcp.active", { port: mcpPort })
                    : t("settings.mcp.stopped")}
                </span>
              </span>
            </div>

            <div className="mt-3">
              <button
                type="button"
                role="switch"
                aria-checked={mcpActive}
                disabled={isTogglingMcp || !isTauriEnvironment()}
                onClick={() => onToggleMcpServer(!mcpActive)}
                className="flex w-full cursor-pointer items-center justify-between gap-3 rounded-[12px] border border-[var(--content-border)] bg-[var(--content-bg)] px-3.5 py-2.5 text-left transition-colors hover:border-[var(--glass-border-strong)] disabled:cursor-not-allowed disabled:opacity-60"
              >
                <div className="min-w-0">
                  <p className="text-[12.5px] font-medium text-primary">
                    {isTogglingMcp
                      ? mcpActive
                        ? t("settings.mcp.stopping")
                        : t("settings.mcp.starting")
                      : mcpActive
                        ? t("settings.mcp.enabledLabel")
                        : t("settings.mcp.enableLabel")}
                  </p>
                  <p className="truncate text-[11px] text-secondary">
                    {t("settings.mcp.switchDesc")}
                  </p>
                </div>
                <span
                  aria-hidden="true"
                  className={`relative inline-flex h-6 w-11 shrink-0 items-center rounded-full transition-colors duration-200 ${
                    mcpActive
                      ? "bg-[var(--accent-primary)]"
                      : "border border-[var(--content-border)] bg-[var(--glass-pill-bg)]"
                  }`}
                >
                  <span
                    className={`inline-block h-4 w-4 transform rounded-full bg-white shadow-sm transition-transform duration-200 ${
                      mcpActive ? "translate-x-6" : "translate-x-1"
                    }`}
                  />
                </span>
              </button>
            </div>

            {mcpActive && (
              <div className="mt-3 space-y-3 border-t border-[var(--content-divider)] pt-3">
                {/* Connected Agents Live Block */}
                <div className="flex flex-col gap-1.5">
                  <span className="text-[11px] font-semibold uppercase tracking-wider text-muted">
                    {t("settings.mcp.connectedAgent")}
                  </span>
                  {mcpClients.length > 0 ? (
                    <ul className="space-y-1.5">
                      {mcpClients.map((client) => (
                        <li
                          key={client.sessionId}
                          className="flex flex-wrap items-center justify-between gap-2 rounded-[12px] border border-[var(--content-border)] bg-[var(--content-bg)] px-3 py-2"
                        >
                          <div className="flex min-w-0 items-center gap-2.5">
                            <span className="badge-success flex h-7 w-7 shrink-0 items-center justify-center rounded-[8px] border">
                              <Plug className="h-3.5 w-3.5" />
                            </span>
                            <div className="min-w-0">
                              <p className="truncate text-[12.5px] font-semibold text-primary">
                                {client.name}
                                {client.version ? (
                                  <span className="numeric-tabular ml-1.5 text-[11px] font-normal text-muted">
                                    v{client.version}
                                  </span>
                                ) : null}
                              </p>
                              <p className="numeric-tabular truncate text-[11px] text-secondary">
                                {t("settings.mcp.connectedAt", {
                                  connected: formatConnectedTime(
                                    client.connectedAt,
                                  ),
                                  lastSeen: formatConnectedTime(
                                    client.lastSeenAt,
                                  ),
                                })}
                              </p>
                            </div>
                          </div>

                          <button
                            type="button"
                            onClick={() =>
                              onDisconnectMcpClient(client.sessionId)
                            }
                            className="btn-semantic-danger inline-flex shrink-0 cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3 py-1 text-[11.5px] font-semibold"
                          >
                            <Unplug className="h-3 w-3" />
                            <span>{t("settings.mcp.disconnect")}</span>
                          </button>
                        </li>
                      ))}
                    </ul>
                  ) : (
                    <div className="flex flex-wrap items-center justify-between gap-2 rounded-[12px] border border-[var(--content-border)] bg-[var(--content-bg)] px-3.5 py-2.5 text-[12px] text-secondary">
                      <span>{t("settings.mcp.waitingLocal")}</span>
                      <code className="numeric-tabular text-[11px] text-muted">
                        {mcpStatus?.url ?? `http://127.0.0.1:${mcpPort}/mcp`}
                      </code>
                    </div>
                  )}
                </div>

                {/* Format Selector + 1-Click Copy Config + Collapsible JSON Preview */}
                <div className="flex flex-col gap-2.5">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <span className="text-[11px] font-semibold uppercase tracking-wider text-muted">
                      {t("settings.mcp.snippetFormat")}
                    </span>
                    <div
                      role="group"
                      aria-label={t("settings.mcp.snippetFormatAria")}
                      className="relative grid grid-cols-2 rounded-[10px] border border-[var(--content-border)] bg-[var(--content-bg)] p-0.5"
                    >
                      <span
                        aria-hidden="true"
                        className="liquid-glass-active pointer-events-none absolute inset-y-0.5 left-0.5 w-[calc(50%-2px)] rounded-[8px] transition-transform duration-200 ease-out"
                        style={{
                          transform:
                            mcpConfigFormat === "standard"
                              ? "translateX(100%)"
                              : "translateX(0%)",
                        }}
                      />
                      <button
                        type="button"
                        onClick={() => {
                          setMcpConfigFormat("antigravity");
                          setCopiedMcpConfig(false);
                        }}
                        className={`relative z-10 cursor-pointer whitespace-nowrap rounded-[8px] px-3 py-1 text-[11.5px] font-medium transition-colors duration-200 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50 ${
                          mcpConfigFormat === "antigravity"
                            ? "text-primary"
                            : "text-secondary hover:text-primary"
                        }`}
                      >
                        Antigravity
                      </button>
                      <button
                        type="button"
                        onClick={() => {
                          setMcpConfigFormat("standard");
                          setCopiedMcpConfig(false);
                        }}
                        className={`relative z-10 cursor-pointer whitespace-nowrap rounded-[8px] px-3 py-1 text-[11.5px] font-medium transition-colors duration-200 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50 ${
                          mcpConfigFormat === "standard"
                            ? "text-primary"
                            : "text-secondary hover:text-primary"
                        }`}
                      >
                        Standard MCP (url)
                      </button>
                    </div>
                  </div>

                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <button
                      type="button"
                      onClick={() => {
                        onCopyMcpConfig(mcpSnippet);
                        setCopiedMcpConfig(true);
                        window.setTimeout(() => setCopiedMcpConfig(false), 2200);
                      }}
                      className="liquid-glass-primary inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3.5 py-1.5 text-[12px] font-semibold transition-transform active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50"
                    >
                      {copiedMcpConfig ? (
                        <Check className="h-3.5 w-3.5" strokeWidth={2.2} />
                      ) : (
                        <Copy className="h-3.5 w-3.5" />
                      )}
                      <span>
                        {copiedMcpConfig
                          ? t("settings.mcp.configCopied")
                          : t("settings.mcp.copyConfig")}
                      </span>
                    </button>

                    <button
                      type="button"
                      aria-expanded={showMcpJsonPreview}
                      onClick={() => setShowMcpJsonPreview((prev) => !prev)}
                      className="text-semantic-info inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap text-[11.5px] font-medium hover:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50"
                    >
                      <span>
                        {showMcpJsonPreview
                          ? t("settings.mcp.hidePreview")
                          : t("settings.mcp.showPreview")}
                      </span>
                      <ChevronDown
                        className={`h-3.5 w-3.5 transition-transform ${
                          showMcpJsonPreview ? "rotate-180" : ""
                        }`}
                      />
                    </button>
                  </div>
                </div>

                {showMcpJsonPreview && (
                  <pre className="custom-scrollbar overflow-x-auto rounded-[12px] border border-[var(--content-border)] bg-[var(--content-bg)] p-3 font-mono text-[11.5px] leading-relaxed text-primary select-text">
                    {mcpSnippet}
                  </pre>
                )}

                {/* Discreet Security & Permissions Reminder */}
                <p className="numeric-tabular text-[11px] leading-relaxed text-muted">
                  {t("settings.mcp.permissions", {
                    tracks: tp(
                      "common.trackCount.one",
                      "common.trackCount.other",
                      mcpStatus?.indexedTrackCount ?? 0,
                    ),
                  })}
                </p>
              </div>
            )}

            {/* Discreet Collapsible MCP Connection Guide */}
            <div className="mt-3 border-t border-[var(--content-divider)] pt-3">
              <button
                type="button"
                onClick={() => setShowMcpGuide((prev) => !prev)}
                aria-expanded={showMcpGuide}
                className="text-semantic-info inline-flex cursor-pointer items-center gap-1.5 text-[11.5px] font-medium hover:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50"
              >
                <HelpCircle className="h-3.5 w-3.5 shrink-0" />
                <span>{t("settings.mcp.guideToggle")}</span>
                <ChevronDown
                  className={`h-3.5 w-3.5 transition-transform ${
                    showMcpGuide ? "rotate-180" : ""
                  }`}
                />
              </button>

              {showMcpGuide && (
                <div className="animate-hig-collapse mt-2 space-y-1.5 rounded-[12px] border border-[var(--content-border)] bg-[var(--content-bg)] px-3.5 py-2.5 text-[11.5px] leading-relaxed text-secondary">
                  <p>
                    <strong className="text-primary">Antigravity</strong>
                    {t("settings.mcp.guideAntigravityBefore")}
                    <code className="text-primary">Antigravity</code> (
                    <code className="text-primary">serverUrl</code>)
                    {t("settings.mcp.guideAntigravityMid")}
                    <code className="text-primary">mcp_config.json</code>.
                  </p>
                  <p>
                    <strong className="text-primary">
                      Standard MCP (Claude Desktop, Claude Code, Cursor, Hermes…)
                    </strong>
                    {t("settings.mcp.guideAntigravityBefore")}
                    <code className="text-primary">Standard MCP (url)</code>
                    {t("settings.mcp.guideStandardMid")}
                    <code className="text-primary">mcp.json</code> /{" "}
                    <code className="text-primary">claude_desktop_config.json</code>
                    ).
                  </p>
                  <p>
                    <strong className="text-primary">
                      {t("settings.mcp.guideNoMcpTitle")}
                    </strong>
                    {t("settings.mcp.guideNoMcpBefore")}
                    <strong className="text-primary">
                      {t("aiCard.title")}
                    </strong>
                    {t("settings.mcp.guideNoMcpAfter")}
                  </p>
                </div>
              )}
            </div>

            {/* Library Index Export (JSON / CSV) */}
            <div className="mt-3 flex flex-wrap items-center justify-between gap-2 border-t border-[var(--content-divider)] pt-3">
              <div className="min-w-0">
                <span className="text-[11px] font-semibold uppercase tracking-wider text-muted">
                  {t("settings.mcp.libraryIndexTitle")}
                </span>
                <p className="mt-0.5 text-[11.5px] leading-snug text-secondary">
                  {t("settings.mcp.libraryIndexDesc")}
                </p>
                <p className="numeric-tabular mt-0.5 text-[11px] text-muted">
                  {libraryTrackCount > 0
                    ? tp(
                        "settings.mcp.readyToExport.one",
                        "settings.mcp.readyToExport.other",
                        libraryTrackCount,
                      )
                    : t("settings.mcp.importToExportIndex")}
                </p>
              </div>
              <div className="flex flex-wrap items-center gap-1.5">
                <button
                  type="button"
                  disabled={libraryTrackCount === 0 || !isTauriEnvironment()}
                  onClick={() => void onExportLibraryIndex("json")}
                  className="liquid-glass-pill inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3 py-1.5 text-[11.5px] font-medium text-primary transition-transform active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50 disabled:cursor-not-allowed disabled:opacity-45"
                >
                  <FileSpreadsheet className="h-3.5 w-3.5 shrink-0 text-emerald-400" />
                  <span>{t("settings.mcp.exportJson")}</span>
                </button>
                <button
                  type="button"
                  disabled={libraryTrackCount === 0 || !isTauriEnvironment()}
                  onClick={() => void onExportLibraryIndex("csv")}
                  className="liquid-glass-pill inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3 py-1.5 text-[11.5px] font-medium text-primary transition-transform active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50 disabled:cursor-not-allowed disabled:opacity-45"
                >
                  <FileSpreadsheet className="h-3.5 w-3.5 shrink-0 text-amber-400" />
                  <span>{t("settings.mcp.exportCsv")}</span>
                </button>
              </div>
            </div>

            {mcpError && (
              <div className="badge-danger mt-3 rounded-[12px] border px-3 py-2 text-[11.5px]">
                {mcpError}
              </div>
            )}
          </div>
        );
      })()}

      {/* Discreet About Footer */}
      <div className="flex flex-wrap items-center justify-between gap-2 rounded-[18px] border border-[var(--content-border)] bg-[var(--content-card-bg)] px-4 py-3 text-[12px] text-secondary">
        <div className="flex flex-wrap items-center gap-2">
          <Info className="h-3.5 w-3.5 shrink-0 text-muted" />
          <span className="font-medium text-primary">
            TagCrate v{appVersion}
          </span>
          <span className="text-muted">·</span>
          <span>
            {depsStatus?.platform === "macos"
              ? "macOS"
              : depsStatus?.platform === "windows"
                ? "Windows"
                : depsStatus?.platform === "linux"
                  ? "Linux"
                  : typeof navigator !== "undefined" &&
                      navigator.userAgent.includes("Mac")
                    ? "macOS"
                    : "Windows"}
          </span>
          <span className="text-muted">·</span>
          <span className="text-muted">Open-source (MIT)</span>
        </div>

        <a
          href="https://github.com/Justinbdna/tagcrate/releases"
          target="_blank"
          rel="noreferrer"
          className="text-semantic-info inline-flex items-center gap-1.5 text-[11.5px] font-medium hover:underline"
        >
          <span>{t("settings.about.githubReleases")}</span>
          <ExternalLink className="h-3 w-3" />
        </a>
      </div>
    </section>
  );
}
