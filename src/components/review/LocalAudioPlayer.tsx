import { useEffect, useRef, useState } from "react";
import { Pause, Play, Volume2, VolumeX } from "lucide-react";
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
  const audioRef = useRef<HTMLAudioElement | null>(null);
  const [isPlaying, setIsPlaying] = useState(false);
  const [currentTime, setCurrentTime] = useState(0);
  const [duration, setDuration] = useState(0);
  const [probedDuration, setProbedDuration] = useState(0);
  const [volume, setVolume] = useState(0.85);
  const [isMuted, setIsMuted] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);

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
      audio.muted = isMuted;
      audio.load();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sourcePath]);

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

    try {
      await audio.play();
      setIsPlaying(true);
    } catch {
      setIsPlaying(false);
      setLoadError(
        `Lecture impossible pour « ${fileName} » dans la WebView.`,
      );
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
    const audio = audioRef.current;
    const nextMuted = !isMuted;
    setIsMuted(nextMuted);
    if (audio) {
      audio.muted = nextMuted;
    }
  };

  const handleVolumeChange = (nextVol: number) => {
    const audio = audioRef.current;
    setVolume(nextVol);
    if (nextVol > 0 && isMuted) {
      setIsMuted(false);
      if (audio) audio.muted = false;
    }
    if (audio) {
      audio.volume = nextVol;
    }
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
            const rawDur = e.currentTarget.duration;
            const dur = Number.isFinite(rawDur) && rawDur > 0 ? rawDur : 0;
            setDuration(dur);
            if (dur > 0) {
              onDurationDetected?.(Math.round(dur));
            }
          }}
          onTimeUpdate={(e) => setCurrentTime(e.currentTarget.currentTime)}
          onEnded={() => {
            setIsPlaying(false);
            setCurrentTime(0);
          }}
          onError={() => {
            setIsPlaying(false);
            setLoadError(
              `Format ou accès audio non lisible pour « ${fileName} ».`,
            );
          }}
        />
      )}

      <div className={`flex min-w-0 items-center ${compact ? "gap-2" : "gap-3"}`}>
        <button
          type="button"
          onClick={() => void togglePlay()}
          disabled={!isNative}
          aria-label={isPlaying ? "Mettre en pause" : "Lire l'extrait local"}
          title={
            isNative
              ? isPlaying
                ? "Pause"
                : "Écouter le fichier local"
              : "Lecture audio disponible dans l'app desktop Tauri"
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
            aria-label="Position de lecture"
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

        <div className="flex shrink-0 items-center gap-1">
          <button
            type="button"
            onClick={toggleMute}
            disabled={!isNative}
            aria-label={isMuted ? "Réactiver le son" : "Couper le son"}
            className={`flex cursor-pointer items-center justify-center rounded-full text-secondary hover:bg-white/[0.06] hover:text-primary disabled:opacity-45 ${
              compact ? "h-6 w-6" : "h-7 w-7"
            }`}
          >
            {isMuted || volume === 0 ? (
              <VolumeX className="h-3.5 w-3.5" />
            ) : (
              <Volume2 className="h-3.5 w-3.5" />
            )}
          </button>
          <input
            type="range"
            min={0}
            max={1}
            step={0.05}
            value={isMuted ? 0 : volume}
            disabled={!isNative}
            onChange={(e) => handleVolumeChange(Number(e.target.value))}
            aria-label="Volume"
            className={`${compact ? "w-10" : "w-16"} cursor-pointer accent-sky-400 disabled:opacity-45`}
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
