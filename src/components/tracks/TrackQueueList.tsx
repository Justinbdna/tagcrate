import {
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  Check,
  CheckCircle2,
  ChevronDown,
  Copy,
  ExternalLink,
  FileAudio2,
  FolderOpen,
  ListPlus,
  Loader2,
  Music,
  Pencil,
  Search,
  ShieldAlert,
  Sparkles,
  Trash2,
  X,
} from "lucide-react";
import { useI18n } from "../../hooks/useI18n";
import { localizeBackendMessage } from "../../i18n";
import type { Language, TranslationKey } from "../../i18n";
import { toLocalAssetUrl } from "../../services/tauriBridge";
import { AddToPlaylistPopover } from "../playlists/AddToPlaylistPopover";
import type {
  AudioTrackItem,
  DuplicateGroup,
  KeyFormat,
  Playlist,
  TrackStatus,
} from "../../types/track";
import {
  formatDuplicateBadgeLabel,
  formatFileSize,
} from "../../utils/format";
import { formatKeyBadge } from "../../utils/musicalKey";

interface TrackQueueListProps {
  tracks: AudioTrackItem[];
  duplicateGroupByTrackId: ReadonlyMap<string, DuplicateGroup>;
  onOpenDuplicates: (groupKey?: string) => void;
  onRemoveTrack: (id: string) => void;
  onLookupTrack: (id: string) => void;
  onOpenReviewTrack: (id: string) => void;
  onRevealExportedFile: (path: string) => void;
  onClearAll: () => void;
  onPickFolder: () => void;
  onPickFiles: () => void;
  isScanning: boolean;
  isRunningBatch: boolean;
  batchAction: "lookup" | "export" | null;
  isResumedSession?: boolean;
  keyFormat?: KeyFormat;
  proDjMode?: boolean;
  playlists?: Playlist[];
  onAddTracksToPlaylist?: (playlistId: string, tracks: AudioTrackItem[]) => void;
  onCreatePlaylistAndAddTracks?: (name: string, tracks: AudioTrackItem[]) => void;
  query?: string;
  onQueryChange?: (next: string) => void;
  selectedExt?: string;
  onSelectedExtChange?: (next: string) => void;
  initialScrollTop?: number;
  onScrollTopChange?: (scrollTop: number) => void;
}

function normalizeSearchText(value: string): string {
  return value
    .normalize("NFD")
    .replace(/[\u0300-\u036f]/g, "")
    .toLowerCase();
}

interface RoundedCheckboxProps {
  checked: boolean;
  indeterminate?: boolean;
  onChange: () => void;
  ariaLabel: string;
}

function RoundedCheckbox({
  checked,
  indeterminate = false,
  onChange,
  ariaLabel,
}: RoundedCheckboxProps) {
  const isActive = checked || indeterminate;
  return (
    <button
      type="button"
      role="checkbox"
      aria-checked={indeterminate ? "mixed" : checked}
      aria-label={ariaLabel}
      onClick={onChange}
      className={`flex h-4 w-4 shrink-0 cursor-pointer items-center justify-center rounded-[6px] border transition-all duration-150 active:scale-[0.92] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/65 focus-visible:ring-offset-1 focus-visible:ring-offset-transparent ${
        isActive
          ? "border-[var(--accent-primary)] bg-[var(--accent-primary)] text-white shadow-[0_1px_4px_var(--accent-glow)]"
          : "border-[var(--content-border)] bg-[var(--content-card-bg)] text-transparent hover:border-[var(--accent-primary)]/60 hover:bg-[var(--content-card-hover)]"
      }`}
    >
      {indeterminate && !checked ? (
        <svg
          viewBox="0 0 12 12"
          fill="none"
          aria-hidden="true"
          className="animate-hig-check h-2.5 w-2.5"
        >
          <path
            d="M2.5 6H9.5"
            stroke="currentColor"
            strokeWidth="2"
            strokeLinecap="round"
          />
        </svg>
      ) : checked ? (
        <svg
          viewBox="0 0 12 12"
          fill="none"
          aria-hidden="true"
          className="animate-hig-check h-2.5 w-2.5"
        >
          <path
            d="M2.25 6.25L4.75 8.75L9.75 3.5"
            stroke="currentColor"
            strokeWidth="2"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </svg>
      ) : null}
    </button>
  );
}

function getHumanReviewSublineKey(track: AudioTrackItem): TranslationKey {
  if (track.status === "failed") {
    return "tracks.reviewSublineFailed";
  }
  if (track.candidates && track.candidates.length > 0) {
    return "tracks.reviewSublineCandidates";
  }
  if (track.hasProtectedKeyword) {
    return "tracks.reviewSublineProtected";
  }
  return "tracks.reviewSublineDefault";
}

const STATUS_BADGE_META: Record<
  TrackStatus,
  { labelKey: TranslationKey; className: string }
> = {
  pending: {
    labelKey: "tracks.status.pending",
    className:
      "border-[var(--content-border)] bg-[var(--content-card-bg)] text-secondary",
  },
  processing: {
    labelKey: "tracks.status.processingLookup",
    className: "badge-info",
  },
  completed: {
    labelKey: "tracks.status.identified",
    className: "badge-success",
  },
  needs_review: {
    labelKey: "tracks.status.needsReview",
    className: "badge-warning",
  },
  failed: {
    labelKey: "tracks.status.failed",
    className: "badge-danger",
  },
};

interface TrackQueueRowProps {
  track: AudioTrackItem;
  index: number;
  translateY: number;
  dupGroup?: DuplicateGroup;
  isBusy: boolean;
  isRunningBatch: boolean;
  isProcessingExport: boolean;
  isResumedSession: boolean;
  keyFormat: KeyFormat;
  proDjMode: boolean;
  language: Language;
  t: (key: TranslationKey, params?: Record<string, string | number>) => string;
  artworkSrc?: string;
  isArtworkBroken: boolean;
  isSelected: boolean;
  onToggleSelect: (id: string) => void;
  onArtworkError: (src: string) => void;
  onOpenDuplicates: (groupKey?: string) => void;
  onOpenReviewTrack: (id: string) => void;
  onRevealExportedFile: (path: string) => void;
  onLookupTrack: (id: string) => void;
  onRemoveTrack: (id: string) => void;
  onOpenPlaylistPicker: (track: AudioTrackItem, anchorEl: HTMLElement) => void;
}

const TrackQueueRow = memo(function TrackQueueRow({
  track,
  index,
  translateY,
  dupGroup,
  isBusy,
  isRunningBatch,
  isProcessingExport,
  isResumedSession,
  keyFormat,
  proDjMode,
  language,
  t,
  artworkSrc,
  isArtworkBroken,
  isSelected,
  onToggleSelect,
  onArtworkError,
  onOpenDuplicates,
  onOpenReviewTrack,
  onRevealExportedFile,
  onLookupTrack,
  onRemoveTrack,
  onOpenPlaylistPicker,
}: TrackQueueRowProps) {
  const badge =
    track.status === "completed" && track.exportedPath
      ? {
          label: t("tracks.status.exported"),
          className: STATUS_BADGE_META.completed.className,
        }
      : track.status === "processing"
        ? {
            label: isProcessingExport
              ? t("tracks.status.processingExport")
              : t("tracks.status.processingLookup"),
            className: STATUS_BADGE_META.processing.className,
          }
        : {
            label: t(STATUS_BADGE_META[track.status].labelKey),
            className: STATUS_BADGE_META[track.status].className,
          };
  const isReviewable =
    track.status === "needs_review" || track.status === "failed";
  const isExported =
    track.status === "completed" && Boolean(track.exportedPath);
  const meta = track.metadata;
  const keyBadge = formatKeyBadge(
    meta?.initialKey ?? meta?.camelotKey ?? meta?.musicalKey,
    keyFormat,
  );
  const showGreenCheck =
    track.status === "completed" &&
    (Boolean(track.exportedPath) || isResumedSession);
  const canShowImage = Boolean(artworkSrc) && !isArtworkBroken;

  return (
    <li
      style={{ transform: `translateY(${translateY}px)` }}
      className={`group absolute left-0 top-0 grid h-[60px] w-full grid-cols-[54px_minmax(0,1fr)_70px_78px_106px_124px] items-center gap-3 rounded-[14px] px-2.5 py-2.5 transition-colors ${
        isSelected
          ? "bg-sky-500/12"
          : "hover:bg-[var(--content-card-hover)]"
      }`}
    >
      <div className="flex items-center justify-center gap-1.5">
        <RoundedCheckbox
          checked={isSelected}
          onChange={() => onToggleSelect(track.id)}
          ariaLabel={t("tracks.selectTrackAria", { fileName: track.fileName })}
        />
        <span className="numeric-tabular w-5 text-center text-[11.5px] font-medium text-muted">
          {index + 1}
        </span>
      </div>

      <div className="flex min-w-0 items-center gap-3">
        <div className="relative flex h-10 w-10 shrink-0 items-center justify-center overflow-hidden rounded-[10px] border border-[var(--content-border)] bg-[var(--content-card-bg)] shadow-sm">
          {canShowImage && artworkSrc ? (
            <img
              src={artworkSrc}
              alt={meta?.album ?? track.fileName}
              loading="lazy"
              decoding="async"
              onError={() => onArtworkError(artworkSrc)}
              className="h-full w-full object-cover"
            />
          ) : (
            <Music className="h-4 w-4 text-sky-400" strokeWidth={1.85} />
          )}
        </div>

        <div className="min-w-0 flex-1">
          <div className="flex min-w-0 items-center gap-1.5">
            <p
              className="min-w-0 truncate text-[13px] font-medium text-primary"
              title={track.sourcePath}
            >
              {meta ? `${meta.artist} — ${meta.title}` : track.fileName}
            </p>
            {track.hasProtectedKeyword && (
              <span
                title={`${t("tracks.protectedBadge")} — ${t("tracks.protectedTooltip")}`}
                aria-label={t("tracks.protectedBadge")}
                className="badge-warning inline-flex h-5 shrink-0 items-center justify-center gap-1 rounded-full border px-1.5 text-[10px] font-semibold xl:px-2"
              >
                <ShieldAlert className="h-3 w-3 shrink-0" />
                <span className="hidden whitespace-nowrap xl:inline">
                  {t("tracks.protectedBadge")}
                </span>
              </span>
            )}
            {dupGroup && (
              <button
                type="button"
                onClick={() => onOpenDuplicates(dupGroup.groupKey)}
                disabled={isBusy}
                title={t("tracks.openDuplicatesTitle", {
                  count: dupGroup.trackIds.length,
                })}
                className="badge-duplicate inline-flex shrink-0 cursor-pointer items-center gap-1 whitespace-nowrap rounded-full border px-2 py-0.5 text-[10px] font-semibold transition-transform hover:scale-105 disabled:cursor-not-allowed disabled:opacity-50"
              >
                <Copy className="h-2.5 w-2.5" />
                <span>
                  {formatDuplicateBadgeLabel(dupGroup.trackIds.length, language)}
                </span>
              </button>
            )}
          </div>

          {meta ? (
            <p className="truncate text-[11px] text-secondary">
              {meta.album}
              {meta.year ? ` (${meta.year})` : ""}
              {meta.genre ? ` · ${meta.genre}` : ""}
              {proDjMode && meta.bpm ? ` · ${meta.bpm} BPM` : ""}
              {proDjMode && keyBadge ? ` · ${keyBadge}` : ""}
              {` · ${t("tracks.albumArtistMeta", { artist: meta.albumArtist })}`}
              {meta.discTotal && meta.discTotal > 1
                ? ` · ${t("tracks.discMeta", { disc: meta.discNumber ?? 1, total: meta.discTotal })}`
                : ""}
            </p>
          ) : isReviewable ? (
            <p
              title={
                track.status === "failed" && track.reviewReason
                  ? localizeBackendMessage(track.reviewReason, language)
                  : undefined
              }
              className={`truncate text-[11px] font-medium ${
                track.status === "failed"
                  ? "text-semantic-danger"
                  : "text-semantic-warning"
              }`}
            >
              {track.status === "failed" && track.reviewReason
                ? localizeBackendMessage(track.reviewReason, language)
                : t(getHumanReviewSublineKey(track))}
            </p>
          ) : (
            <p className="truncate text-[11px] text-muted">
              {track.parentFolder}
            </p>
          )}
        </div>
      </div>

      <span className="w-fit rounded-full border border-[var(--content-border)] bg-[var(--content-card-bg)] px-2.5 py-0.5 text-[10.5px] font-semibold tracking-wider text-secondary">
        {track.extension}
      </span>

      <span className="numeric-tabular text-right text-[12px] text-secondary">
        {formatFileSize(track.sizeBytes, language)}
      </span>

      <div className="flex justify-center">
        {isReviewable ? (
          <button
            type="button"
            onClick={() => onOpenReviewTrack(track.id)}
            title={t("tracks.openReviewTitle")}
            className={`cursor-pointer whitespace-nowrap rounded-full border px-2.5 py-0.5 text-[10.5px] font-semibold transition-transform hover:scale-105 ${badge.className}`}
          >
            {badge.label}
          </button>
        ) : isExported && track.exportedPath ? (
          <button
            type="button"
            onClick={() => onRevealExportedFile(track.exportedPath!)}
            title={t("tracks.revealExportedTitle")}
            className={`inline-flex cursor-pointer items-center gap-1 whitespace-nowrap rounded-full border px-2.5 py-0.5 text-[10.5px] font-semibold transition-transform hover:scale-105 hover:brightness-105 ${badge.className}`}
          >
            <CheckCircle2 className="h-3 w-3 shrink-0" />
            <span>{badge.label}</span>
            <ExternalLink className="h-2.5 w-2.5 shrink-0 opacity-75" />
          </button>
        ) : (
          <span
            title={
              track.exportedPath ??
              (track.reviewReason
                ? localizeBackendMessage(track.reviewReason, language)
                : undefined)
            }
            className={`inline-flex items-center gap-1 whitespace-nowrap rounded-full border px-2.5 py-0.5 text-[10.5px] font-semibold ${badge.className}`}
          >
            {showGreenCheck && <CheckCircle2 className="h-3 w-3 shrink-0" />}
            <span>{badge.label}</span>
          </span>
        )}
      </div>

      <div className="flex items-center justify-end gap-1">
        <button
          type="button"
          onClick={(e) => onOpenPlaylistPicker(track, e.currentTarget)}
          title={t("tracks.addToPlaylistTitle")}
          aria-label={t("tracks.addToPlaylistAria", {
            fileName: track.fileName,
          })}
          className="flex h-7 w-7 cursor-pointer items-center justify-center rounded-full border border-[var(--content-border)] bg-[var(--content-card-bg)] text-secondary transition-colors hover:bg-sky-500/15 hover:text-sky-400"
        >
          <ListPlus className="h-3.5 w-3.5" />
        </button>

        <button
          type="button"
          onClick={() => onOpenReviewTrack(track.id)}
          disabled={isRunningBatch || track.status === "processing"}
          title={t("tracks.editTrackTitle")}
          aria-label={t("tracks.editTrackAria", { fileName: track.fileName })}
          className={`flex h-7 w-7 cursor-pointer items-center justify-center rounded-full border border-[var(--content-border)] bg-[var(--content-card-bg)] transition-colors disabled:cursor-not-allowed disabled:opacity-40 ${
            isReviewable
              ? "text-semantic-warning hover:bg-amber-500/15"
              : "text-secondary hover:bg-white/10 hover:text-primary"
          }`}
        >
          <Pencil className="h-3.5 w-3.5" />
        </button>

        <button
          type="button"
          onClick={() => onLookupTrack(track.id)}
          disabled={isRunningBatch || track.status === "processing"}
          title={t("tracks.lookupTrackTitle")}
          aria-label={t("tracks.lookupTrackAria", { fileName: track.fileName })}
          className="flex h-7 w-7 cursor-pointer items-center justify-center rounded-full border border-[var(--content-border)] bg-[var(--content-card-bg)] text-sky-400 transition-colors hover:bg-sky-500/20 disabled:cursor-wait disabled:opacity-50"
        >
          {track.status === "processing" ? (
            <Loader2 className="h-3.5 w-3.5 animate-spin" />
          ) : (
            <Sparkles className="h-3.5 w-3.5" />
          )}
        </button>

        <button
          type="button"
          onClick={() => onRemoveTrack(track.id)}
          disabled={isRunningBatch}
          aria-label={t("tracks.removeTrackAria", { fileName: track.fileName })}
          className="flex h-7 w-7 cursor-pointer items-center justify-center rounded-full text-muted opacity-60 transition-all hover:bg-rose-500/15 hover:text-rose-400 hover:opacity-100 disabled:cursor-not-allowed disabled:opacity-30"
        >
          <X className="h-3.5 w-3.5" />
        </button>
      </div>
    </li>
  );
});

export function TrackQueueList({
  tracks,
  duplicateGroupByTrackId,
  onOpenDuplicates,
  onRemoveTrack,
  onLookupTrack,
  onOpenReviewTrack,
  onRevealExportedFile,
  onClearAll,
  onPickFolder,
  onPickFiles,
  isScanning,
  isRunningBatch,
  batchAction,
  isResumedSession = false,
  keyFormat = "camelot",
  proDjMode = false,
  playlists = [],
  onAddTracksToPlaylist,
  onCreatePlaylistAndAddTracks,
  query: controlledQuery,
  onQueryChange,
  selectedExt: controlledSelectedExt,
  onSelectedExtChange,
  initialScrollTop = 0,
  onScrollTopChange,
}: TrackQueueListProps) {
  const { language, t, tp } = useI18n();
  const isBusy = isScanning || isRunningBatch;
  const [internalQuery, setInternalQuery] = useState("");
  const [internalSelectedExt, setInternalSelectedExt] = useState<string>("ALL");
  const query = controlledQuery ?? internalQuery;
  const setQuery = useCallback(
    (next: string) => {
      if (onQueryChange) onQueryChange(next);
      else setInternalQuery(next);
    },
    [onQueryChange],
  );
  const selectedExt = controlledSelectedExt ?? internalSelectedExt;
  const setSelectedExt = useCallback(
    (next: string) => {
      if (onSelectedExtChange) onSelectedExtChange(next);
      else setInternalSelectedExt(next);
    },
    [onSelectedExtChange],
  );
  const [formatMenuOpen, setFormatMenuOpen] = useState(false);
  const [selectedTrackIds, setSelectedTrackIds] = useState<Set<string>>(
    () => new Set(),
  );
  const [playlistPicker, setPlaylistPicker] = useState<{
    anchorEl: HTMLElement;
    tracks: AudioTrackItem[];
  } | null>(null);
  const formatMenuRef = useRef<HTMLDivElement | null>(null);
  const listContainerRef = useRef<HTMLDivElement | null>(null);
  const [brokenArtworkUrls, setBrokenArtworkUrls] = useState<Set<string>>(
    () => new Set(),
  );

  const handleArtworkError = useCallback((src: string) => {
    setBrokenArtworkUrls((prev) => {
      if (prev.has(src)) return prev;
      const next = new Set(prev);
      next.add(src);
      return next;
    });
  }, []);

  const handleToggleSelectTrack = useCallback((id: string) => {
    setSelectedTrackIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) {
        next.delete(id);
      } else {
        next.add(id);
      }
      return next;
    });
  }, []);

  const handleOpenPlaylistPicker = useCallback(
    (track: AudioTrackItem, anchorEl: HTMLElement) => {
      setPlaylistPicker((prev) =>
        prev?.anchorEl === anchorEl ? null : { anchorEl, tracks: [track] },
      );
    },
    [],
  );

  // Drop deleted track IDs from selection
  useEffect(() => {
    setSelectedTrackIds((prev) => {
      if (prev.size === 0) return prev;
      const existing = new Set(tracks.map((t) => t.id));
      let changed = false;
      const next = new Set<string>();
      for (const id of prev) {
        if (existing.has(id)) {
          next.add(id);
        } else {
          changed = true;
        }
      }
      return changed ? next : prev;
    });
  }, [tracks]);

  useEffect(() => {
    if (!formatMenuOpen) return;
    const handlePointerDown = (event: MouseEvent) => {
      if (
        formatMenuRef.current &&
        !formatMenuRef.current.contains(event.target as Node)
      ) {
        setFormatMenuOpen(false);
      }
    };
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") setFormatMenuOpen(false);
    };
    window.addEventListener("mousedown", handlePointerDown);
    window.addEventListener("keydown", handleKeyDown);
    return () => {
      window.removeEventListener("mousedown", handlePointerDown);
      window.removeEventListener("keydown", handleKeyDown);
    };
  }, [formatMenuOpen]);

  const formatCounts = useMemo(() => {
    const counts = new Map<string, number>();
    for (const t of tracks) {
      counts.set(t.extension, (counts.get(t.extension) ?? 0) + 1);
    }
    return Array.from(counts.entries()).sort((a, b) => b[1] - a[1]);
  }, [tracks]);

  useEffect(() => {
    if (
      selectedExt !== "ALL" &&
      !formatCounts.some(([ext]) => ext === selectedExt)
    ) {
      setSelectedExt("ALL");
    }
  }, [formatCounts, selectedExt]);

  const activeFormatCount =
    selectedExt === "ALL"
      ? tracks.length
      : (formatCounts.find(([ext]) => ext === selectedExt)?.[1] ?? 0);
  const activeFormatLabel =
    selectedExt === "ALL"
      ? t("tracks.filterAll", { count: tracks.length })
      : `.${selectedExt} (${activeFormatCount})`;

  const filteredTracks = useMemo(() => {
    const normalized = normalizeSearchText(query.trim());
    return tracks.filter((track) => {
      const matchesExt =
        selectedExt === "ALL" || track.extension === selectedExt;
      const matchesQuery =
        normalized.length === 0 ||
        normalizeSearchText(track.fileName).includes(normalized) ||
        normalizeSearchText(track.parentFolder).includes(normalized) ||
        (track.metadata
          ? normalizeSearchText(track.metadata.title).includes(normalized) ||
            normalizeSearchText(track.metadata.artist).includes(normalized) ||
            normalizeSearchText(track.metadata.album).includes(normalized) ||
            normalizeSearchText(track.metadata.albumArtist).includes(normalized)
          : false);
      return matchesExt && matchesQuery;
    });
  }, [tracks, query, selectedExt]);

  const allFilteredSelected =
    filteredTracks.length > 0 &&
    filteredTracks.every((t) => selectedTrackIds.has(t.id));
  const someFilteredSelected =
    !allFilteredSelected &&
    filteredTracks.some((t) => selectedTrackIds.has(t.id));

  const selectedTracks = useMemo(
    () => tracks.filter((t) => selectedTrackIds.has(t.id)),
    [tracks, selectedTrackIds],
  );

  const handleToggleSelectAllVisible = () => {
    setSelectedTrackIds((prev) => {
      const next = new Set(prev);
      if (allFilteredSelected) {
        for (const t of filteredTracks) next.delete(t.id);
      } else {
        for (const t of filteredTracks) next.add(t.id);
      }
      return next;
    });
  };

  const rowVirtualizer = useVirtualizer({
    count: filteredTracks.length,
    getScrollElement: () => listContainerRef.current,
    estimateSize: () => 64,
    overscan: 8,
    getItemKey: (index) => filteredTracks[index]?.id ?? index,
  });

  const didMountFilterRef = useRef(false);

  // Restauration exacte de la position de scroll au retour depuis la File de révision (#89)
  useLayoutEffect(() => {
    const el = listContainerRef.current;
    if (!el || initialScrollTop <= 0) return;
    el.scrollTop = initialScrollTop;
    const rafId = window.requestAnimationFrame(() => {
      if (listContainerRef.current) {
        listContainerRef.current.scrollTop = initialScrollTop;
      }
    });
    return () => window.cancelAnimationFrame(rafId);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    if (!didMountFilterRef.current) {
      didMountFilterRef.current = true;
      return;
    }
    listContainerRef.current?.scrollTo({ top: 0 });
    onScrollTopChange?.(0);
  }, [query, selectedExt, onScrollTopChange]);

  return (
    <section className="content-surface flex min-h-0 flex-1 flex-col overflow-hidden rounded-[24px]">
      {/* Toolbar inside content surface */}
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-[var(--content-divider)] px-5 py-3.5">
        <div className="flex min-w-[220px] flex-1 items-center gap-2.5 rounded-full border border-[var(--content-border)] bg-[var(--content-card-bg)] px-3.5 py-2 focus-within:ring-2 focus-within:ring-[var(--accent-primary)]/40">
          <Search className="h-3.5 w-3.5 shrink-0 text-muted" />
          <input
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder={t("tracks.filterPlaceholder")}
            className="w-full bg-transparent text-[12.5px] text-primary placeholder:text-muted focus:outline-none"
          />
          {query && (
            <button
              type="button"
              onClick={() => setQuery("")}
              aria-label={t("tracks.clearSearchAria")}
              className="cursor-pointer text-muted hover:text-primary"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          )}
        </div>

        {/* Compact Format Filter Dropdown */}
        <div ref={formatMenuRef} className="relative">
          <button
            type="button"
            onClick={() => setFormatMenuOpen((prev) => !prev)}
            aria-haspopup="listbox"
            aria-expanded={formatMenuOpen}
            className="liquid-glass-pill flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3 py-1.5 text-[11.5px] font-semibold text-primary"
          >
            <span className="numeric-tabular">{activeFormatLabel}</span>
            <ChevronDown
              className={`h-3.5 w-3.5 text-secondary transition-transform duration-150 ${
                formatMenuOpen ? "rotate-180" : ""
              }`}
            />
          </button>

          {formatMenuOpen && (
            <div
              role="listbox"
              aria-label={t("tracks.filterByFormatAria")}
              className="modal-surface animate-hig-popover origin-top-left absolute left-0 top-full z-30 mt-1.5 min-w-[164px] rounded-[16px] p-1.5"
            >
              <button
                type="button"
                role="option"
                aria-selected={selectedExt === "ALL"}
                onClick={() => {
                  setSelectedExt("ALL");
                  setFormatMenuOpen(false);
                }}
                className={`flex w-full cursor-pointer items-center justify-between gap-3 rounded-[10px] px-3 py-1.5 text-left text-[12px] font-medium transition-colors ${
                  selectedExt === "ALL"
                    ? "bg-sky-500/15 text-primary"
                    : "text-secondary hover:bg-[var(--content-card-hover)] hover:text-primary"
                }`}
              >
                <span className="tabular-nums">
                  {t("tracks.filterAll", { count: tracks.length })}
                </span>
                {selectedExt === "ALL" && (
                  <Check className="text-semantic-info h-3.5 w-3.5 shrink-0" />
                )}
              </button>

              {formatCounts.map(([ext, count]) => {
                const isSelected = selectedExt === ext;
                return (
                  <button
                    key={ext}
                    type="button"
                    role="option"
                    aria-selected={isSelected}
                    onClick={() => {
                      setSelectedExt(ext);
                      setFormatMenuOpen(false);
                    }}
                    className={`flex w-full cursor-pointer items-center justify-between gap-3 rounded-[10px] px-3 py-1.5 text-left text-[12px] font-medium transition-colors ${
                      isSelected
                        ? "bg-sky-500/15 text-primary"
                        : "text-secondary hover:bg-[var(--content-card-hover)] hover:text-primary"
                    }`}
                  >
                    <span className="tabular-nums">
                      .{ext} ({count})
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

        {/* Quick queue actions */}
        <div className="flex flex-wrap items-center gap-1.5">
          {selectedTracks.length > 0 && onAddTracksToPlaylist && (
            <div className="flex items-center gap-1.5 rounded-full border border-sky-400/35 bg-sky-500/12 py-0.5 pl-3 pr-1">
              <span className="numeric-tabular whitespace-nowrap text-[11.5px] font-semibold text-primary">
                {tp(
                  "tracks.selectionCount.one",
                  "tracks.selectionCount.other",
                  selectedTracks.length,
                )}
              </span>
              <button
                type="button"
                onClick={(e) =>
                  setPlaylistPicker({
                    anchorEl: e.currentTarget,
                    tracks: selectedTracks,
                  })
                }
                className="liquid-glass-primary inline-flex cursor-pointer items-center gap-1 whitespace-nowrap rounded-full px-2.5 py-1 text-[11px] font-semibold"
              >
                <ListPlus className="h-3 w-3" />
                <span>{t("tracks.playlistShort")}</span>
              </button>
              <button
                type="button"
                onClick={() => setSelectedTrackIds(new Set())}
                aria-label={t("tracks.clearSelectionAria")}
                className="flex h-6 w-6 cursor-pointer items-center justify-center rounded-full text-secondary hover:bg-white/10 hover:text-primary"
              >
                <X className="h-3 w-3" />
              </button>
            </div>
          )}
          <button
            type="button"
            onClick={onPickFolder}
            disabled={isBusy}
            title={t("tracks.addFolderTitle")}
            className="liquid-glass-pill flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3 py-1.5 text-[11.5px] font-medium text-primary disabled:cursor-not-allowed disabled:opacity-50"
          >
            <FolderOpen className="h-3.5 w-3.5 text-sky-400" />
            <span>{t("tracks.addFolder")}</span>
          </button>
          <button
            type="button"
            onClick={onPickFiles}
            disabled={isBusy}
            title={t("tracks.addFilesTitle")}
            className="liquid-glass-pill flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3 py-1.5 text-[11.5px] font-medium text-primary disabled:cursor-not-allowed disabled:opacity-50"
          >
            <FileAudio2 className="h-3.5 w-3.5 text-indigo-400" />
            <span>{t("tracks.addFiles")}</span>
          </button>
          <button
            type="button"
            onClick={onClearAll}
            disabled={isBusy}
            title={t("tracks.clearQueueTitle")}
            className="btn-semantic-danger flex cursor-pointer items-center gap-1 whitespace-nowrap rounded-full px-3 py-1.5 text-[11.5px] font-semibold disabled:cursor-not-allowed disabled:opacity-50"
          >
            <Trash2 className="h-3.5 w-3.5" />
            <span>{t("tracks.clearQueue")}</span>
          </button>
        </div>
      </div>

      {/* Column Headers */}
      <div
        style={{ scrollbarGutter: "stable" }}
        className="grid grid-cols-[54px_minmax(0,1fr)_70px_78px_106px_124px] items-center gap-3 overflow-y-hidden border-b border-[var(--content-divider)] px-5 py-2 text-[10.5px] font-semibold uppercase tracking-[0.12em] text-muted"
      >
        <div className="flex items-center justify-center gap-1.5">
          <RoundedCheckbox
            checked={allFilteredSelected}
            indeterminate={someFilteredSelected}
            onChange={handleToggleSelectAllVisible}
            ariaLabel={t("tracks.selectAllAria")}
          />
          <span className="w-5 text-center">#</span>
        </div>
        <span>{t("tracks.col.fileAndMeta")}</span>
        <span>{t("tracks.col.format")}</span>
        <span className="text-right">{t("tracks.col.size")}</span>
        <span className="text-center">{t("tracks.col.status")}</span>
        <span className="text-right">{t("tracks.col.actions")}</span>
      </div>

      {/* Scrollable Virtualized Track List (Clean, Crisp Content Layer) */}
      <div
        ref={listContainerRef}
        style={{ scrollbarGutter: "stable" }}
        onScroll={(e) => onScrollTopChange?.(e.currentTarget.scrollTop)}
        className="custom-scrollbar min-h-0 flex-1 overflow-x-hidden overflow-y-auto px-2.5 py-2"
      >
        {filteredTracks.length === 0 ? (
          <div className="flex h-40 flex-col items-center justify-center text-center text-[13px] text-muted">
            {t("tracks.emptyFilter")}
          </div>
        ) : (
          <ul
            className="relative w-full"
            style={{ height: `${rowVirtualizer.getTotalSize()}px` }}
          >
            {rowVirtualizer.getVirtualItems().map((virtualRow) => {
              const track = filteredTracks[virtualRow.index];
              if (!track) return null;
              const artworkSrc = track.localArtworkPath
                ? toLocalAssetUrl(track.localArtworkPath)
                : track.metadata?.artworkUrl
                  ? track.metadata.artworkUrl
                  : track.embeddedArtworkPath
                    ? toLocalAssetUrl(track.embeddedArtworkPath)
                    : undefined;
              return (
                <TrackQueueRow
                  key={virtualRow.key}
                  track={track}
                  index={virtualRow.index}
                  translateY={virtualRow.start}
                  dupGroup={duplicateGroupByTrackId.get(track.id)}
                  isBusy={isBusy}
                  isRunningBatch={isRunningBatch}
                  isProcessingExport={
                    batchAction === "export" && track.status === "processing"
                  }
                  isResumedSession={isResumedSession}
                  keyFormat={keyFormat}
                  proDjMode={proDjMode}
                  language={language}
                  t={t}
                  artworkSrc={artworkSrc}
                  isArtworkBroken={
                    Boolean(artworkSrc) &&
                    brokenArtworkUrls.has(artworkSrc as string)
                  }
                  isSelected={selectedTrackIds.has(track.id)}
                  onToggleSelect={handleToggleSelectTrack}
                  onArtworkError={handleArtworkError}
                  onOpenDuplicates={onOpenDuplicates}
                  onOpenReviewTrack={onOpenReviewTrack}
                  onRevealExportedFile={onRevealExportedFile}
                  onLookupTrack={onLookupTrack}
                  onRemoveTrack={onRemoveTrack}
                  onOpenPlaylistPicker={handleOpenPlaylistPicker}
                />
              );
            })}
          </ul>
        )}
      </div>

      <AddToPlaylistPopover
        anchorEl={playlistPicker?.anchorEl ?? null}
        playlists={playlists}
        title={
          playlistPicker && playlistPicker.tracks.length > 1
            ? t("tracks.addMultipleToPlaylistTitle", {
                count: playlistPicker.tracks.length,
              })
            : t("tracks.addToPlaylistTitle")
        }
        onSelectPlaylist={(playlistId) => {
          if (playlistPicker && onAddTracksToPlaylist) {
            onAddTracksToPlaylist(playlistId, playlistPicker.tracks);
            if (playlistPicker.tracks.length > 1) {
              setSelectedTrackIds(new Set());
            }
          }
        }}
        onCreateAndAdd={(name) => {
          if (playlistPicker && onCreatePlaylistAndAddTracks) {
            onCreatePlaylistAndAddTracks(name, playlistPicker.tracks);
            if (playlistPicker.tracks.length > 1) {
              setSelectedTrackIds(new Set());
            }
          }
        }}
        onClose={() => setPlaylistPicker(null)}
      />
    </section>
  );
}
