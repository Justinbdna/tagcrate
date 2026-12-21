import { useEffect, useRef, useState, type CSSProperties } from "react";
import { Pause, Play, Volume1, Volume2, VolumeX } from "lucide-react";
import { useAudioSettings } from "../../hooks/useAudioSettings";
import { useI18n, useOnLanguageChange } from "../../hooks/useI18n";
import {
  formatAudioVolumeLabel,
  getAudioVolumeIconLevel,
  getEffectiveAudioVolume,
} from "../../utils/audioSettings";
import {
  isTauriEnvironment,
  probeAudioDuration,
  toLocalAssetUrl,
} from "../../services/tauriBridge";

interface LocalAudioPlayerProps {
  sourcePath: string;
  fileName: string;
  externalPauseSignal?: number;
  onPlayStart?: () => void;
  onDurationDetected?: (durationSecs: number) => void;
  /** Durée (secondes) lue côté Rust (`lofty`), utilisée tant que `<audio>` ne fournit pas de durée valide (ex. `.flac` WebView2). */
  fallbackDurationSecs?: number;
  compact?: boolean;
}

function formatSeconds(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds < 0) return "0:00";
  const whole = Math.floor(seconds);
  const mins = Math.floor(whole / 60);
  const secs = whole % 60;
  return `${mins}:${secs.toString().padStart(2, "0")}`;
}

export function LocalAudioPlayer({
  sourcePath,
  fileName,
  externalPauseSignal,
  onPlayStart,
  onDurationDetected,
  fallbackDurationSecs,
  compact = false,
}: LocalAudioPlayerProps) {
  const { language, t } = useI18n();
  const audioRef = useRef<HTMLAudioElement | null>(null);
  const [isPlaying, setIsPlaying] = useState(false);
  const [currentTime, setCurrentTime] = useState(0);
  const [duration, setDuration] = useState(0);
  const [probedDuration, setProbedDuration] = useState(0);
  const { volume, muted, setVolume, toggleMuted } = useAudioSettings();
  const [loadError, setLoadError] = useState<string | null>(null);
  useOnLanguageChange(() => setLoadError(null));

  const effectiveVolume = getEffectiveAudioVolume({ volume, muted });
  const volumePercent = Math.round(effectiveVolume * 100);
  const volumeIconLevel = getAudioVolumeIconLevel({ volume, muted });
  const volumeLabel = formatAudioVolumeLabel(
    { volume, muted },
    t("audio.muted"),
    language === "fr" ? " " : "",
  );

  const isNative = isTauriEnvironment();
  const assetUrl = isNative ? toLocalAssetUrl(sourcePath) : "";
  const hasRealDuration = Number.isFinite(duration) && duration > 0;
  const validFallback =
    Number.isFinite(fallbackDurationSecs) && (fallbackDurationSecs ?? 0) > 0
      ? (fallbackDurationSecs as number)
      : 0;
  const displayDuration = hasRealDuration
    ? duration
    : validFallback > 0
      ? validFallback
      : probedDuration;

  useEffect(() => {
    const audio = audioRef.current;
    setIsPlaying(false);
    setCurrentTime(0);
    setDuration(0);
    setProbedDuration(0);
    setLoadError(null);
    if (audio) {
      audio.pause();
      audio.currentTime = 0;
      audio.volume = volume;
      audio.muted = muted;
      audio.load();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sourcePath]);

  // Synchronisation temps réel du volume et du mute global sur chaque lecteur actif
  useEffect(() => {
    const audio = audioRef.current;
    if (!audio) return;
    audio.volume = volume;
    audio.muted = muted;
  }, [volume, muted]);

  // Fallback léger côté backend (lofty -> ffmpeg) pour les sessions restaurées sans durationSecs
  // ou les fichiers FLAC dont l'en-tête STREAMINFO a total_samples = 0.
  useEffect(() => {
    if (!isNative || hasRealDuration || validFallback > 0 || !sourcePath) return;
    let active = true;
    void probeAudioDuration(sourcePath)
      .then((secs) => {
        if (active && secs && Number.isFinite(secs) && secs > 0) {
          setProbedDuration(secs);
          onDurationDetected?.(Math.round(secs));
        }
      })
      .catch(() => {
        // Non-bloquant
      });
    return () => {
      active = false;
    };
  }, [isNative, hasRealDuration, validFallback, sourcePath, onDurationDetected]);

  useEffect(() => {
    if (externalPauseSignal === undefined || externalPauseSignal === 0) return;
    const audio = audioRef.current;
    if (audio && !audio.paused) {
      audio.pause();
    }
    setIsPlaying(false);
  }, [externalPauseSignal]);

  useEffect(() => {
    const audio = audioRef.current;
    return () => {
      if (audio) {
        audio.pause();
        audio.currentTime = 0;
      }
    };
  }, []);

  const togglePlay = async () => {
    const audio = audioRef.current;
    if (!audio || !isNative) return;
    setLoadError(null);

    if (isPlaying) {
      audio.pause();
      setIsPlaying(false);
      return;
    }

    onPlayStart?.();

    // Garantit l'application immédiate du volume/mute avant démarrage (zéro pic à 100 %)
    audio.volume = volume;
    audio.muted = muted;

    try {
      await audio.play();
      setIsPlaying(true);
    } catch {
      setIsPlaying(false);
      setLoadError(t("audio.playError", { fileName }));
    }
  };

  const handleSeek = (nextTime: number) => {
    const audio = audioRef.current;
    if (!audio || displayDuration <= 0) return;
    const clamped = Math.max(0, Math.min(nextTime, displayDuration));
    audio.currentTime = clamped;
    setCurrentTime(clamped);
  };

  const toggleMute = () => {
    toggleMuted();
  };

  const handleVolumeChange = (nextVol: number) => {
    setVolume(nextVol);
  };

  return (
    <div
      className={`border border-[var(--content-border)] bg-[var(--content-card-bg)] ${
        compact ? "rounded-[14px] px-2.5 py-2" : "rounded-[16px] px-3.5 py-2.5"
      }`}
    >
      {isNative && (
        <audio
          ref={audioRef}
          src={assetUrl}
          preload="metadata"
          onLoadedMetadata={(e) => {
            e.currentTarget.volume = volume;
            e.currentTarget.muted = muted;
            const rawDur = e.currentTarget.duration;
            const dur = Number.isFinite(rawDur) && rawDur > 0 ? rawDur : 0;
            setDuration(dur);
            if (dur > 0) {
              onDurationDetected?.(Math.round(dur));
            }
          }}
          onPlay={(e) => {
            e.currentTarget.volume = volume;
            e.currentTarget.muted = muted;
          }}
          onTimeUpdate={(e) => setCurrentTime(e.currentTarget.currentTime)}
          onEnded={() => {
            setIsPlaying(false);
            setCurrentTime(0);
          }}
          onError={() => {
            setIsPlaying(false);
            setLoadError(t("audio.formatError", { fileName }));
          }}
        />
      )}

      <div className={`flex min-w-0 items-center ${compact ? "gap-2" : "gap-3"}`}>
        <button
          type="button"
          onClick={() => void togglePlay()}
          disabled={!isNative}
          aria-label={isPlaying ? t("audio.pauseAria") : t("audio.playAria")}
          title={
            isNative
              ? isPlaying
                ? t("audio.pauseTitle")
                : t("audio.playTitle")
              : t("audio.desktopOnlyTitle")
          }
          className={`liquid-glass-pill flex shrink-0 cursor-pointer items-center justify-center rounded-full text-primary disabled:cursor-not-allowed disabled:opacity-45 ${
            compact ? "h-8 w-8" : "h-9 w-9"
          }`}
        >
          {isPlaying ? (
            <Pause
              className={`${compact ? "h-3.5 w-3.5" : "h-4 w-4"} text-sky-400`}
              strokeWidth={2.2}
            />
          ) : (
            <Play
              className={`ml-0.5 ${compact ? "h-3.5 w-3.5" : "h-4 w-4"} text-sky-400`}
              strokeWidth={2.2}
            />
          )}
        </button>

        <div
          className={`flex min-w-0 flex-1 items-center ${compact ? "gap-1.5" : "gap-2.5"}`}
        >
          <span
            className={`shrink-0 text-right font-medium tabular-nums text-secondary ${
              compact ? "w-8 text-[10.5px]" : "w-9 text-[11px]"
            }`}
          >
            {formatSeconds(currentTime)}
          </span>
          <input
            type="range"
            min={0}
            max={displayDuration > 0 ? displayDuration : 100}
            step={0.1}
            value={
              displayDuration > 0
                ? Math.min(currentTime, displayDuration)
                : 0
            }
            disabled={!isNative || displayDuration <= 0}
            onChange={(e) => handleSeek(Number(e.target.value))}
            aria-label={t("audio.seekAria")}
            className="h-1.5 min-w-0 flex-1 cursor-pointer accent-sky-400 disabled:cursor-default disabled:opacity-45"
          />
          <span
            className={`shrink-0 font-medium tabular-nums text-muted ${
              compact ? "w-8 text-[10.5px]" : "w-9 text-[11px]"
            }`}
          >
            {formatSeconds(displayDuration)}
          </span>
        </div>

        <div className="flex shrink-0 items-center gap-1.5">
          <button
            type="button"
            onClick={toggleMute}
            disabled={!isNative}
            aria-label={muted ? t("audio.unmuteAria") : t("audio.muteAria")}
            title={
              muted
                ? t("audio.unmuteTitle", { mutedLabel: t("audio.muted") })
                : t("audio.muteTitle", { volumeLabel })
            }
            className={`flex cursor-pointer items-center justify-center rounded-full text-secondary transition-transform duration-150 hover:bg-white/[0.06] hover:text-primary active:scale-95 disabled:opacity-45 ${
              compact ? "h-6 w-6" : "h-7 w-7"
            }`}
          >
            {volumeIconLevel === "mute" ? (
              <VolumeX className="h-3.5 w-3.5 text-muted" />
            ) : volumeIconLevel === "low" ? (
              <Volume1 className="h-3.5 w-3.5" />
            ) : (
              <Volume2 className="h-3.5 w-3.5" />
            )}
          </button>
          <input
            type="range"
            min={0}
            max={100}
            step={1}
            value={volumePercent}
            disabled={!isNative}
            onChange={(e) => handleVolumeChange(Number(e.target.value) / 100)}
            aria-label={t("audio.volumeSliderAria")}
            aria-valuetext={volumeLabel}
            title={t("audio.volumeTooltip", { volumeLabel })}
            style={{ "--slider-fill": `${volumePercent}%` } as CSSProperties}
            className={`apple-volume-slider apple-volume-slider--compact ${compact ? "w-11" : "w-16"} cursor-pointer ${
              muted ? "opacity-55" : ""
            }`}
          />
        </div>
      </div>

      {loadError && (
        <p className="text-semantic-warning mt-1.5 text-[11px] font-medium">
          {loadError}
        </p>
      )}
    </div>
  );
}
