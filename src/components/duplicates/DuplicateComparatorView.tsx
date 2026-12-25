import { useEffect, useMemo, useState } from "react";
import {
  Check,
  CheckCircle2,
  ChevronLeft,
  ChevronRight,
  Copy,
  Folder,
  Music,
  Trash2,
  Users,
} from "lucide-react";
import { useI18n } from "../../hooks/useI18n";
import { makeDuplicatePairKey } from "../../hooks/useTrackLibrary";
import { toLocalAssetUrl } from "../../services/tauriBridge";
import type { AudioTrackItem, DuplicateGroup } from "../../types/track";
import { formatFileSize } from "../../utils/format";
import { LocalAudioPlayer } from "../review/LocalAudioPlayer";

interface DuplicateComparatorViewProps {
  groups: DuplicateGroup[];
  tracks: AudioTrackItem[];
  selectedGroupKey: string | null;
  dismissedPairs: ReadonlySet<string>;
  onSelectGroup: (groupKey: string) => void;
  onKeepTrack: (keepId: string, dropId: string, keptLabel: string) => void;
  onKeepBoth: (idA: string, idB: string) => void;
  onDeleteBoth: (idA: string, idB: string) => void;
  onKeepSelected: (keepIds: string[], dropIds: string[]) => void;
  onKeepAll: (trackIds: string[]) => void;
  onDeleteAll: (trackIds: string[]) => void;
  onBackToLibrary: () => void;
}

const MULTI_BADGE_CLASSES = [
  "badge-info",
  "badge-duplicate",
  "badge-warning",
  "badge-success",
];

const LOSSLESS_EXTENSIONS = new Set(["FLAC", "WAV", "ALAC", "AIFF"]);

function isLosslessExtension(ext: string): boolean {
  return LOSSLESS_EXTENSIONS.has(ext.trim().toUpperCase());
}

/**
 * Comparateur de qualité audio strictement technique :
 * 1. Lossless > Lossy
 * 2. Débit réel (kbps)
 * 3. Fréquence d'échantillonnage (Hz)
 * 4. Profondeur de bits (bitDepth)
 * Ne départage jamais sur la taille brute en octets (sizeBytes).
 */
function compareAudioQuality(a: AudioTrackItem, b: AudioTrackItem): number {
  const losslessDiff =
    Number(isLosslessExtension(a.extension)) -
    Number(isLosslessExtension(b.extension));
  if (losslessDiff !== 0) return losslessDiff;

  const bitrateDiff = (a.bitrateKbps ?? 0) - (b.bitrateKbps ?? 0);
  if (bitrateDiff !== 0) return bitrateDiff;

  const sampleRateDiff = (a.sampleRateHz ?? 0) - (b.sampleRateHz ?? 0);
  if (sampleRateDiff !== 0) return sampleRateDiff;

  return (a.bitDepth ?? 0) - (b.bitDepth ?? 0);
}

function formatSampleRate(hz: number | undefined, locale: string): string {
  if (!hz || hz <= 0) return "";
  return `${(hz / 1000).toLocaleString(locale, { maximumFractionDigits: 1 })} kHz`;
}

function TrackCompareCard({
  badgeLabel,
  accentClass,
  track,
  isRecommended,
  isTie,
  isMultiMode,
  isSelected,
  onToggleSelect,
  onKeepOnlyThis,
  externalPauseSignal,
  onPlayStart,
}: {
  badgeLabel: string;
  accentClass: string;
  track: AudioTrackItem;
  isRecommended: boolean;
  isTie?: boolean;
  isMultiMode: boolean;
  isSelected?: boolean;
  onToggleSelect?: () => void;
  onKeepOnlyThis?: () => void;
  externalPauseSignal: number;
  onPlayStart: () => void;
}) {
  const { language, locale, t } = useI18n();
  const [artworkBroken, setArtworkBroken] = useState(false);
  const artworkSrc = track.localArtworkPath
    ? toLocalAssetUrl(track.localArtworkPath)
    : track.metadata?.artworkUrl
      ? track.metadata.artworkUrl
      : track.embeddedArtworkPath
        ? toLocalAssetUrl(track.embeddedArtworkPath)
        : undefined;

  useEffect(() => {
    setArtworkBroken(false);
  }, [track.id, artworkSrc]);

  const displayTitle = track.metadata
    ? `${track.metadata.artist} — ${track.metadata.title}`
    : track.fileName;
  const showFileNameSubline = displayTitle !== track.fileName;
  const isLossless = isLosslessExtension(track.extension);

  const bitrateParts: string[] = [];
  if (track.bitrateKbps) bitrateParts.push(`${track.bitrateKbps} kbps`);
  const sr = formatSampleRate(track.sampleRateHz, locale);
  if (sr) bitrateParts.push(sr);
  if (track.bitDepth) bitrateParts.push(`${track.bitDepth}-bit`);
  const bitrateLabel = bitrateParts.length > 0 ? bitrateParts.join(" · ") : "—";

  return (
    <article
      className={`comparator-card flex h-auto min-w-0 flex-col gap-2.5 overflow-hidden rounded-[20px] p-3 transition-all sm:p-3.5 ${
        isMultiMode && isSelected
          ? "ring-2 ring-sky-400/75 shadow-md"
          : ""
      }`}
    >
      <div className="flex min-w-0 flex-col gap-2.5">
        {/* Card header: Track badge + optional Lossless + Recommended/Tie aligned pixel-perfect */}
        <div className="flex items-center justify-between gap-2">
          <div className="flex min-w-0 items-center gap-1.5">
            {isMultiMode && onToggleSelect && (
              <button
                type="button"
                role="checkbox"
                aria-checked={Boolean(isSelected)}
                aria-label={t("duplicates.selectKeepAria", {
                  badge: badgeLabel,
                })}
                onClick={onToggleSelect}
                className={`flex h-5 w-5 shrink-0 cursor-pointer items-center justify-center rounded-[6px] border transition-colors ${
                  isSelected
                    ? "border-sky-400 bg-sky-500 text-white"
                    : "border-[var(--content-border)] bg-[var(--content-bg)] text-transparent hover:border-sky-400/60"
                }`}
              >
                <Check className="h-3.5 w-3.5" strokeWidth={2.6} />
              </button>
            )}
            <span
              className={`inline-flex shrink-0 items-center whitespace-nowrap rounded-full border px-2.5 py-0.5 text-[10.5px] font-bold uppercase leading-tight tracking-wider ${accentClass}`}
            >
              {badgeLabel}
            </span>
            {isLossless && (
              <span className="badge-info inline-flex shrink-0 items-center whitespace-nowrap rounded-full border px-2 py-0.5 text-[10px] font-semibold leading-tight">
                {t("duplicates.lossless")}
              </span>
            )}
          </div>

          {isRecommended ? (
            <span className="badge-success inline-flex shrink-0 items-center whitespace-nowrap rounded-full border px-2.5 py-0.5 text-[10.5px] font-bold uppercase leading-tight tracking-wider">
              {t("duplicates.recommended")}
            </span>
          ) : isTie ? (
            <span className="inline-flex shrink-0 items-center whitespace-nowrap rounded-full border border-[var(--content-border)] bg-[var(--content-card-bg)] px-2.5 py-0.5 text-[10.5px] font-bold uppercase leading-tight tracking-wider text-secondary">
              {t("duplicates.tie")}
            </span>
          ) : null}
        </div>

        {/* Cover + Track Identity (clickable in multi mode to toggle selection) */}
        <div
          onClick={isMultiMode ? onToggleSelect : undefined}
          className={`flex min-w-0 items-center gap-2.5 ${
            isMultiMode ? "cursor-pointer select-none" : ""
          }`}
        >
          <div className="relative flex h-10 w-10 shrink-0 items-center justify-center overflow-hidden rounded-[10px] border border-[var(--content-border)] bg-[var(--content-card-bg)] shadow-sm">
            {artworkSrc && !artworkBroken ? (
              <img
                src={artworkSrc}
                alt={displayTitle}
                loading="lazy"
                decoding="async"
                onError={() => setArtworkBroken(true)}
                className="h-full w-full object-cover"
              />
            ) : (
              <Music className="text-semantic-info h-4 w-4" strokeWidth={1.85} />
            )}
          </div>

          <div className="min-w-0 flex-1">
            <h3
              className="truncate text-[13.5px] font-semibold text-primary sm:text-[14px]"
              title={displayTitle}
            >
              {displayTitle}
            </h3>
            {showFileNameSubline && (
              <p
                className="mt-0.5 truncate font-mono text-[10.5px] text-secondary"
                title={track.fileName}
              >
                {track.fileName}
              </p>
            )}
            {track.metadata && (
              <p className="mt-0.5 truncate text-[10.5px] text-muted">
                {track.metadata.album}
                {track.metadata.year ? ` (${track.metadata.year})` : ""}
                {track.metadata.genre ? ` · ${track.metadata.genre}` : ""}
              </p>
            )}
          </div>
        </div>

        {/* Local Audio Player with mutual auto-stop (compact on all comparator cards) */}
        <LocalAudioPlayer
          sourcePath={track.sourcePath}
          fileName={track.fileName}
          externalPauseSignal={externalPauseSignal}
          onPlayStart={onPlayStart}
          fallbackDurationSecs={track.durationSecs}
          compact
        />

        {/* Uniform High-Contrast Technical Specs Grid (strict truncation, zero overflow) */}
        <div className="modal-subcard grid min-w-0 grid-cols-2 gap-x-2.5 gap-y-1.5 overflow-hidden rounded-[12px] px-2.5 py-2 text-[11px]">
          <div className="flex min-w-0 items-baseline gap-1.5">
            <span className="shrink-0 text-[10px] font-semibold uppercase tracking-wider text-muted">
              {t("duplicates.format")}
            </span>
            <span className="min-w-0 truncate font-semibold text-primary">
              {track.extension}
            </span>
          </div>

          <div className="flex min-w-0 items-baseline gap-1.5">
            <span className="shrink-0 text-[10px] font-semibold uppercase tracking-wider text-muted">
              {t("duplicates.audio")}
            </span>
            <span className="min-w-0 truncate font-semibold tabular-nums text-primary">
              {bitrateLabel}
            </span>
          </div>

          <div className="flex min-w-0 items-baseline gap-1.5">
            <span className="shrink-0 text-[10px] font-semibold uppercase tracking-wider text-muted">
              {t("duplicates.size")}
            </span>
            <span className="min-w-0 truncate font-semibold tabular-nums text-primary">
              {formatFileSize(track.sizeBytes, language)}
            </span>
          </div>

          <div
            className="flex min-w-0 items-center gap-1.5"
            title={`${track.parentFolder} — ${track.sourcePath}`}
          >
            <Folder className="text-semantic-warning h-3.5 w-3.5 shrink-0" />
            <span className="min-w-0 flex-1 truncate font-semibold text-primary">
              {track.parentFolder}
            </span>
          </div>
        </div>
      </div>

      {/* Footer inside card: source path + quick 1-click action in 3+ mode */}
      <div className="flex min-w-0 flex-col gap-1.5">
        <p
          className="truncate font-mono text-[10.5px] text-secondary"
          title={track.sourcePath}
        >
          {track.sourcePath}
        </p>

        {isMultiMode && onKeepOnlyThis && (
          <button
            type="button"
            onClick={onKeepOnlyThis}
            className="liquid-glass-pill flex w-full cursor-pointer items-center justify-center gap-1.5 rounded-full px-3 py-1 text-[11px] font-semibold text-primary transition-colors hover:border-sky-400/50"
          >
            <Check className="text-semantic-info h-3 w-3 shrink-0" strokeWidth={2.4} />
            <span className="truncate">{t("duplicates.keepOnlyThis")}</span>
          </button>
        )}
      </div>
    </article>
  );
}

export function DuplicateComparatorView({
  groups,
  tracks,
  selectedGroupKey,
  dismissedPairs,
  onSelectGroup,
  onKeepTrack,
  onKeepBoth,
  onDeleteBoth,
  onKeepSelected,
  onKeepAll,
  onDeleteAll,
  onBackToLibrary,
}: DuplicateComparatorViewProps) {
  const { t } = useI18n();
  const [pauseSignals, setPauseSignals] = useState<Record<string, number>>({});
  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set());

  const trackById = useMemo(
    () => new Map(tracks.map((t) => [t.id, t])),
    [tracks],
  );

  const activeGroupIndex = useMemo(() => {
    if (groups.length === 0) return -1;
    if (!selectedGroupKey) return 0;
    const found = groups.findIndex((g) => g.groupKey === selectedGroupKey);
    return found >= 0 ? found : 0;
  }, [groups, selectedGroupKey]);

  const activeGroup = activeGroupIndex >= 0 ? groups[activeGroupIndex] : null;

  const groupTracks = useMemo(() => {
    if (!activeGroup) return [];
    return activeGroup.trackIds
      .map((id) => trackById.get(id))
      .filter((t): t is AudioTrackItem => Boolean(t));
  }, [activeGroup, trackById]);

  const isMultiMode = groupTracks.length >= 3;

  // Compute recommended best-quality track(s) strictly on audio specs (never sizeBytes)
  const qualitySummary = useMemo(() => {
    if (groupTracks.length === 0) {
      return { bestTrack: null as AudioTrackItem | null, winnerIds: new Set<string>(), isTie: false };
    }
    let bestTrack = groupTracks[0];
    for (let i = 1; i < groupTracks.length; i += 1) {
      if (compareAudioQuality(groupTracks[i], bestTrack) > 0) {
        bestTrack = groupTracks[i];
      }
    }
    const winnerIds = new Set(
      groupTracks
        .filter((t) => compareAudioQuality(t, bestTrack) === 0)
        .map((t) => t.id),
    );
    const isTie = winnerIds.size > 1;
    return { bestTrack, winnerIds, isTie };
  }, [groupTracks]);

  // Reset players and default selection when switching groups or track count changes
  const groupTrackIdsKey = groupTracks.map((t) => t.id).join("|");
  useEffect(() => {
    setPauseSignals((prev) => {
      const next = { ...prev };
      for (const t of groupTracks) {
        next[t.id] = (next[t.id] ?? 0) + 1;
      }
      return next;
    });

    if (groupTracks.length >= 3) {
      if (!qualitySummary.isTie && qualitySummary.bestTrack) {
        setSelectedIds(new Set([qualitySummary.bestTrack.id]));
      } else {
        setSelectedIds(new Set());
      }
    } else {
      setSelectedIds(new Set());
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeGroup?.groupKey, groupTrackIdsKey]);

  // For 2-track A/B mode, resolve the active pair (respecting dismissedPairs)
  const pairTracks = useMemo<[AudioTrackItem | null, AudioTrackItem | null]>(() => {
    if (groupTracks.length < 2) return [null, null];
    for (let i = 0; i < groupTracks.length; i += 1) {
      for (let j = i + 1; j < groupTracks.length; j += 1) {
        if (
          !dismissedPairs.has(
            makeDuplicatePairKey(groupTracks[i].id, groupTracks[j].id),
          )
        ) {
          return [groupTracks[i], groupTracks[j]];
        }
      }
    }
    return [groupTracks[0], groupTracks[1]];
  }, [groupTracks, dismissedPairs]);

  if (!activeGroup || groupTracks.length < 2) {
    return (
      <section className="content-surface flex min-h-0 flex-1 flex-col items-center justify-center gap-4 rounded-[24px] p-8 text-center">
        <div className="badge-success flex h-14 w-14 items-center justify-center rounded-[18px] border">
          <CheckCircle2 className="h-7 w-7" />
        </div>
        <div>
          <h3 className="text-[17px] font-semibold text-primary">
            {t("duplicates.emptyTitle")}
          </h3>
          <p className="mt-1 text-[13px] text-secondary">
            {t("duplicates.emptyDesc")}
          </p>
        </div>
        <button
          type="button"
          onClick={onBackToLibrary}
          className="liquid-glass-primary cursor-pointer whitespace-nowrap rounded-full px-5 py-2 text-[12.5px] font-semibold"
        >
          {t("common.backToLibrary")}
        </button>
      </section>
    );
  }

  const pauseAllExcept = (playingId: string) => {
    setPauseSignals((prev) => {
      const next = { ...prev };
      for (const t of groupTracks) {
        if (t.id !== playingId) {
          next[t.id] = (next[t.id] ?? 0) + 1;
        }
      }
      return next;
    });
  };

  const stopAllPlayers = () => {
    setPauseSignals((prev) => {
      const next = { ...prev };
      for (const t of groupTracks) {
        next[t.id] = (next[t.id] ?? 0) + 1;
      }
      return next;
    });
  };

  const toggleTrackSelection = (id: string) => {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) {
        next.delete(id);
      } else {
        next.add(id);
      }
      return next;
    });
  };

  const [trackA, trackB] = pairTracks;
  const allGroupIds = groupTracks.map((t) => t.id);

  return (
    <section className="flex min-h-0 flex-1 flex-col gap-3.5">
      {/* Compact Group Navigator Bar */}
      <div className="liquid-glass flex shrink-0 flex-wrap items-center justify-between gap-2.5 rounded-[20px] px-3.5 py-2.5 sm:px-4 sm:py-3">
        <div className="relative z-10 flex min-w-0 flex-1 items-center gap-3">
          <div className="badge-duplicate flex h-9 w-9 shrink-0 items-center justify-center rounded-[12px] border">
            <Copy className="h-4 w-4" />
          </div>
          <div className="min-w-0 flex-1">
            <h3 className="truncate text-[14px] font-semibold text-primary sm:text-[14.5px]">
              {activeGroup.displayLabel}
            </h3>
            <p className="truncate text-[11.5px] text-secondary sm:text-[12px]">
              {t("duplicates.groupProgress", {
                fileCount: groupTracks.length,
                current: activeGroupIndex + 1,
                total: groups.length,
              })}
              {isMultiMode && <span>{t("duplicates.multiHint")}</span>}
            </p>
          </div>
        </div>

        {/* Prev / Next Group Switcher */}
        <div className="relative z-10 flex shrink-0 items-center gap-2">
          {groups.length > 1 && (
            <div className="flex items-center gap-1">
              <button
                type="button"
                onClick={() => {
                  stopAllPlayers();
                  const prevIdx =
                    (activeGroupIndex - 1 + groups.length) % groups.length;
                  onSelectGroup(groups[prevIdx].groupKey);
                }}
                aria-label={t("duplicates.prevGroupAria")}
                className="liquid-glass-pill flex h-8 w-8 cursor-pointer items-center justify-center rounded-full text-secondary hover:text-primary"
              >
                <ChevronLeft className="h-4 w-4" />
              </button>
              <button
                type="button"
                onClick={() => {
                  stopAllPlayers();
                  const nextIdx = (activeGroupIndex + 1) % groups.length;
                  onSelectGroup(groups[nextIdx].groupKey);
                }}
                aria-label={t("duplicates.nextGroupAria")}
                className="liquid-glass-pill flex h-8 w-8 cursor-pointer items-center justify-center rounded-full text-secondary hover:text-primary"
              >
                <ChevronRight className="h-4 w-4" />
              </button>
            </div>
          )}
        </div>
      </div>

      {/* Scrollable Comparison Cards Grid: natural card heights (auto-rows-max), never crushed */}
      <div className="custom-scrollbar min-h-0 flex-1 overflow-y-auto pr-1">
        {isMultiMode ? (
          <div className="grid grid-cols-1 auto-rows-max content-start gap-3 pb-4 sm:gap-4 md:grid-cols-2 xl:grid-cols-3">
            {groupTracks.map((track, idx) => {
              const isTop = qualitySummary.winnerIds.has(track.id);
              const isRecommended = !qualitySummary.isTie && isTop;
              const isTie = qualitySummary.isTie && isTop;
              return (
                <TrackCompareCard
                  key={track.id}
                  badgeLabel={t("duplicates.trackBadgeNumber", { num: idx + 1 })}
                  accentClass={
                    MULTI_BADGE_CLASSES[idx % MULTI_BADGE_CLASSES.length]
                  }
                  track={track}
                  isRecommended={isRecommended}
                  isTie={isTie}
                  isMultiMode
                  isSelected={selectedIds.has(track.id)}
                  onToggleSelect={() => toggleTrackSelection(track.id)}
                  onKeepOnlyThis={() => {
                    stopAllPlayers();
                    const dropIds = allGroupIds.filter((id) => id !== track.id);
                    onKeepSelected([track.id], dropIds);
                  }}
                  externalPauseSignal={pauseSignals[track.id] ?? 0}
                  onPlayStart={() => pauseAllExcept(track.id)}
                />
              );
            })}
          </div>
        ) : (
          trackA &&
          trackB && (() => {
            const cmp = compareAudioQuality(trackA, trackB);
            const isPairTie = cmp === 0;
            return (
              <div className="grid grid-cols-1 auto-rows-max content-start gap-3 pb-4 sm:gap-4 md:grid-cols-2">
                <TrackCompareCard
                  badgeLabel={t("duplicates.trackBadgeA")}
                  accentClass="badge-info"
                  track={trackA}
                  isRecommended={cmp > 0}
                  isTie={isPairTie}
                  isMultiMode={false}
                  externalPauseSignal={pauseSignals[trackA.id] ?? 0}
                  onPlayStart={() => pauseAllExcept(trackA.id)}
                />

                <TrackCompareCard
                  badgeLabel={t("duplicates.trackBadgeB")}
                  accentClass="badge-duplicate"
                  track={trackB}
                  isRecommended={cmp < 0}
                  isTie={isPairTie}
                  isMultiMode={false}
                  externalPauseSignal={pauseSignals[trackB.id] ?? 0}
                  onPlayStart={() => pauseAllExcept(trackB.id)}
                />
              </div>
            );
          })()
        )}
      </div>

      {/* Floating Decision Bar */}
      <footer className="liquid-glass flex shrink-0 items-center justify-center rounded-[20px] px-3.5 py-2.5 sm:rounded-[22px] sm:px-5 sm:py-3.5">
        {isMultiMode ? (
          <div className="relative z-10 flex flex-wrap items-center justify-center gap-2 sm:gap-2.5">
            <button
              type="button"
              disabled={selectedIds.size === 0}
              onClick={() => {
                stopAllPlayers();
                const keepIds = allGroupIds.filter((id) => selectedIds.has(id));
                const dropIds = allGroupIds.filter(
                  (id) => !selectedIds.has(id),
                );
                if (dropIds.length === 0) {
                  onKeepAll(keepIds);
                } else {
                  onKeepSelected(keepIds, dropIds);
                }
              }}
              className="liquid-glass-primary flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-4 py-1.5 text-[12px] font-semibold disabled:cursor-not-allowed disabled:opacity-50 sm:px-5 sm:py-2 sm:text-[12.5px]"
            >
              <Check className="h-3.5 w-3.5" strokeWidth={2.4} />
              <span>
                {t("duplicates.keepSelection", { count: selectedIds.size })}
              </span>
            </button>

            <button
              type="button"
              onClick={() => {
                stopAllPlayers();
                onKeepAll(allGroupIds);
              }}
              className="liquid-glass-pill flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3.5 py-1.5 text-[12px] font-medium text-primary sm:px-4 sm:py-2 sm:text-[12.5px]"
            >
              <Users className="text-semantic-success h-3.5 w-3.5" />
              <span>{t("duplicates.keepAll")}</span>
            </button>

            <button
              type="button"
              onClick={() => {
                stopAllPlayers();
                onDeleteAll(allGroupIds);
              }}
              className="btn-semantic-danger flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3.5 py-1.5 text-[12px] font-semibold sm:px-4 sm:py-2 sm:text-[12.5px]"
            >
              <Trash2 className="h-3.5 w-3.5" />
              <span>{t("duplicates.deleteAll")}</span>
            </button>
          </div>
        ) : (
          trackA &&
          trackB && (
            <div className="relative z-10 flex flex-wrap items-center justify-center gap-2 sm:gap-2.5">
              <button
                type="button"
                onClick={() => {
                  stopAllPlayers();
                  onKeepTrack(trackA.id, trackB.id, t("duplicates.trackLabelA"));
                }}
                className="liquid-glass-primary flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-4 py-1.5 text-[12px] font-semibold sm:px-5 sm:py-2 sm:text-[12.5px]"
              >
                <Check className="h-3.5 w-3.5" strokeWidth={2.4} />
                <span>{t("duplicates.keepA")}</span>
              </button>

              <button
                type="button"
                onClick={() => {
                  stopAllPlayers();
                  onKeepTrack(trackB.id, trackA.id, t("duplicates.trackLabelB"));
                }}
                className="btn-semantic-accent flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-4 py-1.5 text-[12px] font-semibold sm:px-5 sm:py-2 sm:text-[12.5px]"
              >
                <Check className="h-3.5 w-3.5" strokeWidth={2.4} />
                <span>{t("duplicates.keepB")}</span>
              </button>

              <button
                type="button"
                onClick={() => {
                  stopAllPlayers();
                  onKeepBoth(trackA.id, trackB.id);
                }}
                className="liquid-glass-pill flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3.5 py-1.5 text-[12px] font-medium text-primary sm:px-4 sm:py-2 sm:text-[12.5px]"
              >
                <Users className="text-semantic-success h-3.5 w-3.5" />
                <span>{t("duplicates.keepBoth")}</span>
              </button>

              <button
                type="button"
                onClick={() => {
                  stopAllPlayers();
                  onDeleteBoth(trackA.id, trackB.id);
                }}
                className="btn-semantic-danger flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3.5 py-1.5 text-[12px] font-semibold sm:px-4 sm:py-2 sm:text-[12.5px]"
              >
                <Trash2 className="h-3.5 w-3.5" />
                <span>{t("duplicates.deleteBoth")}</span>
              </button>
            </div>
          )
        )}
      </footer>
    </section>
  );
}
