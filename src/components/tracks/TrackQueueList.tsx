import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  Check,
  CheckCircle2,
  ChevronDown,
  Copy,
  ExternalLink,
  FileAudio2,
  FolderOpen,
  Loader2,
  Music,
  Pencil,
  Search,
  ShieldAlert,
  Sparkles,
  Trash2,
  X,
} from "lucide-react";
import { toLocalAssetUrl } from "../../services/tauriBridge";
import type {
  AudioTrackItem,
  DuplicateGroup,
  KeyFormat,
  TrackStatus,
} from "../../types/track";
import {
  formatDuplicateBadgeLabel,
  formatFileSize,
} from "../../utils/format";
import { formatKeyBadge } from "../../utils/musicalKey";

interface TrackQueueListProps {
  tracks: AudioTrackItem[];
  duplicateGroups: DuplicateGroup[];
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
}

function getHumanReviewSubline(track: AudioTrackItem): string {
  if (track.status === "failed") {
    return "Erreur lors de l'identification";
  }
  if (track.candidates && track.candidates.length > 0) {
    return "Suggestions disponibles";
  }
  if (track.hasProtectedKeyword) {
    return "Version protégée — à vérifier";
  }
  return "À réviser";
}

const STATUS_BADGE: Record<
  TrackStatus,
  { label: string; className: string }
> = {
  pending: {
    label: "En attente",
    className:
      "border-[var(--content-border)] bg-[var(--content-card-bg)] text-secondary",
  },
  processing: {
    label: "Recherche…",
    className: "badge-info",
  },
  completed: {
    label: "Identifié",
    className: "badge-success",
  },
  needs_review: {
    label: "À réviser",
    className: "badge-warning",
  },
  failed: {
    label: "Erreur",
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
  artworkSrc?: string;
  isArtworkBroken: boolean;
  onArtworkError: (src: string) => void;
  onOpenDuplicates: (groupKey?: string) => void;
  onOpenReviewTrack: (id: string) => void;
  onRevealExportedFile: (path: string) => void;
  onLookupTrack: (id: string) => void;
  onRemoveTrack: (id: string) => void;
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
  artworkSrc,
  isArtworkBroken,
  onArtworkError,
  onOpenDuplicates,
  onOpenReviewTrack,
  onRevealExportedFile,
  onLookupTrack,
  onRemoveTrack,
}: TrackQueueRowProps) {
  const badge =
    track.status === "completed" && track.exportedPath
      ? { label: "Exporté", className: STATUS_BADGE.completed.className }
      : track.status === "processing"
        ? {
            label: isProcessingExport ? "Export…" : "Recherche…",
            className: STATUS_BADGE.processing.className,
          }
        : STATUS_BADGE[track.status];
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
      className="group absolute left-0 top-0 grid h-[60px] w-full grid-cols-[34px_minmax(0,1fr)_72px_78px_106px_96px] items-center gap-3 rounded-[14px] px-2.5 py-2.5 transition-colors hover:bg-[var(--content-card-hover)]"
    >
      <span className="text-center text-[11.5px] font-medium tabular-nums text-muted">
        {index + 1}
      </span>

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
          <div className="flex items-center gap-2">
            <p
              className="truncate text-[13px] font-medium text-primary"
              title={track.sourcePath}
            >
              {meta ? `${meta.artist} — ${meta.title}` : track.fileName}
            </p>
            {track.hasProtectedKeyword && (
              <span
                title="Mot-clé intouchable détecté (Live, Remix, Acoustic, Sped Up, Chopped, Instrumental, Mashup) — protégé contre un écrasement studio Apple Music"
                className="inline-flex shrink-0 items-center gap-1 rounded-full border badge-warning px-2 py-0.5 text-[10px] font-semibold"
              >
                <ShieldAlert className="h-3 w-3" />
                Version protégée
              </span>
            )}
            {dupGroup && (
              <button
                type="button"
                onClick={() => onOpenDuplicates(dupGroup.groupKey)}
                disabled={isBusy}
                title={`Ouvrir le Comparateur A/B (${dupGroup.trackIds.length} fichiers)`}
                className="badge-duplicate inline-flex shrink-0 cursor-pointer items-center gap-1 rounded-full border px-2 py-0.5 text-[10px] font-semibold transition-transform hover:scale-105 disabled:cursor-not-allowed disabled:opacity-50"
              >
                <Copy className="h-2.5 w-2.5" />
                <span>
                  {formatDuplicateBadgeLabel(dupGroup.trackIds.length)}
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
              {` · Album Artist : ${meta.albumArtist}`}
              {meta.discTotal && meta.discTotal > 1
                ? ` · Disque ${meta.discNumber ?? 1}/${meta.discTotal}`
                : ""}
            </p>
          ) : isReviewable ? (
            <p
              className={`truncate text-[11px] font-medium ${
                track.status === "failed"
                  ? "text-semantic-danger"
                  : "text-semantic-warning"
              }`}
            >
              {getHumanReviewSubline(track)}
            </p>
          ) : (
            <p className="truncate text-[11px] text-muted">
              {track.parentFolder}
            </p>
          )}
        </div>
      </div>

      <span className="w-fit rounded-md border border-[var(--content-border)] bg-[var(--content-card-bg)] px-2 py-0.5 text-[10.5px] font-semibold tracking-wider text-secondary">
        {track.extension}
      </span>

      <span className="text-right text-[12px] tabular-nums text-secondary">
        {formatFileSize(track.sizeBytes)}
      </span>

      <div className="flex justify-center">
        {isReviewable ? (
          <button
            type="button"
            onClick={() => onOpenReviewTrack(track.id)}
            title="Ouvrir dans la File de révision"
            className={`cursor-pointer rounded-full border px-2.5 py-0.5 text-[10.5px] font-semibold transition-transform hover:scale-105 ${badge.className}`}
          >
            {badge.label}
          </button>
        ) : isExported && track.exportedPath ? (
          <button
            type="button"
            onClick={() => onRevealExportedFile(track.exportedPath!)}
            title="Afficher le fichier exporté"
            className={`inline-flex cursor-pointer items-center gap-1 rounded-full border px-2.5 py-0.5 text-[10.5px] font-semibold transition-transform hover:scale-105 hover:brightness-105 ${badge.className}`}
          >
            <CheckCircle2 className="h-3 w-3 shrink-0" />
            <span>{badge.label}</span>
            <ExternalLink className="h-2.5 w-2.5 shrink-0 opacity-75" />
          </button>
        ) : (
          <span
            title={track.exportedPath ?? track.reviewReason}
            className={`inline-flex items-center gap-1 rounded-full border px-2.5 py-0.5 text-[10.5px] font-semibold ${badge.className}`}
          >
            {showGreenCheck && <CheckCircle2 className="h-3 w-3 shrink-0" />}
            <span>{badge.label}</span>
          </span>
        )}
      </div>

      <div className="flex items-center justify-end gap-1">
        <button
          type="button"
          onClick={() => onOpenReviewTrack(track.id)}
          disabled={isRunningBatch || track.status === "processing"}
          title="Éditer les métadonnées ou rechercher une autre version"
          aria-label={`Éditer ${track.fileName}`}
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
          title="Identifier cette piste (lecture seule, sans modifier le fichier)"
          aria-label={`Identifier ${track.fileName}`}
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
          aria-label={`Retirer ${track.fileName}`}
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
  duplicateGroups,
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
}: TrackQueueListProps) {
  const isBusy = isScanning || isRunningBatch;
  const [query, setQuery] = useState("");
  const [selectedExt, setSelectedExt] = useState<string>("ALL");
  const [formatMenuOpen, setFormatMenuOpen] = useState(false);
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
      ? `Tous (${tracks.length})`
      : `.${selectedExt} (${activeFormatCount})`;

  const filteredTracks = useMemo(() => {
    const normalized = query.trim().toLowerCase();
    return tracks.filter((track) => {
      const matchesExt =
        selectedExt === "ALL" || track.extension === selectedExt;
      const matchesQuery =
        normalized.length === 0 ||
        track.fileName.toLowerCase().includes(normalized) ||
        track.parentFolder.toLowerCase().includes(normalized) ||
        (track.metadata?.title.toLowerCase().includes(normalized) ?? false) ||
        (track.metadata?.artist.toLowerCase().includes(normalized) ?? false);
      return matchesExt && matchesQuery;
    });
  }, [tracks, query, selectedExt]);

  const rowVirtualizer = useVirtualizer({
    count: filteredTracks.length,
    getScrollElement: () => listContainerRef.current,
    estimateSize: () => 64,
    overscan: 8,
    getItemKey: (index) => filteredTracks[index]?.id ?? index,
  });

  useEffect(() => {
    listContainerRef.current?.scrollTo({ top: 0 });
  }, [query, selectedExt]);

  return (
    <section className="content-surface flex min-h-0 flex-1 flex-col overflow-hidden rounded-[24px]">
      {/* Toolbar inside content surface */}
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-[var(--content-divider)] px-5 py-3.5">
        <div className="flex min-w-[220px] flex-1 items-center gap-2.5 rounded-full border border-[var(--content-border)] bg-[var(--content-card-bg)] px-3.5 py-2">
          <Search className="h-3.5 w-3.5 shrink-0 text-muted" />
          <input
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Filtrer par titre, artiste ou dossier…"
            className="w-full bg-transparent text-[12.5px] text-primary placeholder:text-muted focus:outline-none"
          />
          {query && (
            <button
              type="button"
              onClick={() => setQuery("")}
              aria-label="Effacer la recherche"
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
            className="liquid-glass-pill flex cursor-pointer items-center gap-1.5 rounded-full px-3 py-1.5 text-[11.5px] font-semibold text-primary"
          >
            <span className="tabular-nums">{activeFormatLabel}</span>
            <ChevronDown
              className={`h-3.5 w-3.5 text-secondary transition-transform duration-150 ${
                formatMenuOpen ? "rotate-180" : ""
              }`}
            />
          </button>

          {formatMenuOpen && (
            <div
              role="listbox"
              aria-label="Filtrer par format audio"
              className="modal-surface absolute left-0 top-full z-30 mt-1.5 min-w-[164px] rounded-[16px] p-1.5"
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
                <span className="tabular-nums">Tous ({tracks.length})</span>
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
          {duplicateGroups.length > 0 && (() => {
            const hasMultiples = duplicateGroups.some(
              (group) => group.trackIds.length >= 3,
            );
            return (
              <button
                type="button"
                onClick={() => onOpenDuplicates(duplicateGroups[0]?.groupKey)}
                disabled={isBusy}
                title={
                  hasMultiples
                    ? "Ouvrir le Comparateur audio A/B pour arbitrer les doublons et multiples détectés"
                    : "Ouvrir le Comparateur audio A/B pour arbitrer les doublons détectés"
                }
                className="badge-duplicate flex cursor-pointer items-center gap-1.5 rounded-full border px-3 py-1.5 text-[11.5px] font-semibold transition-transform hover:scale-[1.02] disabled:cursor-not-allowed disabled:opacity-50"
              >
                <Copy className="h-3.5 w-3.5" />
                <span>
                  {hasMultiples ? "Multiples" : "Doublons"} (
                  {duplicateGroups.length})
                </span>
              </button>
            );
          })()}
          <button
            type="button"
            onClick={onPickFolder}
            disabled={isBusy}
            title="Ajouter un autre dossier"
            className="liquid-glass-pill flex cursor-pointer items-center gap-1.5 rounded-full px-3 py-1.5 text-[11.5px] font-medium text-primary disabled:cursor-not-allowed disabled:opacity-50"
          >
            <FolderOpen className="h-3.5 w-3.5 text-sky-400" />
            <span>+ Dossier</span>
          </button>
          <button
            type="button"
            onClick={onPickFiles}
            disabled={isBusy}
            title="Ajouter des fichiers individuels"
            className="liquid-glass-pill flex cursor-pointer items-center gap-1.5 rounded-full px-3 py-1.5 text-[11.5px] font-medium text-primary disabled:cursor-not-allowed disabled:opacity-50"
          >
            <FileAudio2 className="h-3.5 w-3.5 text-indigo-400" />
            <span>+ Fichiers</span>
          </button>
          <button
            type="button"
            onClick={onClearAll}
            disabled={isBusy}
            title="Vider la file d'attente"
            className="btn-semantic-danger flex cursor-pointer items-center gap-1 rounded-full px-3 py-1.5 text-[11.5px] font-semibold disabled:cursor-not-allowed disabled:opacity-50"
          >
            <Trash2 className="h-3.5 w-3.5" />
            <span>Vider</span>
          </button>
        </div>
      </div>

      {/* Column Headers */}
      <div className="grid grid-cols-[34px_minmax(0,1fr)_72px_78px_106px_96px] items-center gap-3 border-b border-[var(--content-divider)] px-5 py-2 text-[10.5px] font-semibold uppercase tracking-[0.12em] text-muted">
        <span className="text-center">#</span>
        <span>Fichier audio &amp; aperçu métadonnées</span>
        <span>Format</span>
        <span className="text-right">Taille</span>
        <span className="text-center">Statut</span>
        <span className="text-right">Actions</span>
      </div>

      {/* Scrollable Virtualized Track List (Clean, Crisp Content Layer) */}
      <div
        ref={listContainerRef}
        className="custom-scrollbar min-h-0 flex-1 overflow-x-hidden overflow-y-auto px-2.5 py-2"
      >
        {filteredTracks.length === 0 ? (
          <div className="flex h-40 flex-col items-center justify-center text-center text-[13px] text-muted">
            Aucune piste ne correspond à ce filtre.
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
                  artworkSrc={artworkSrc}
                  isArtworkBroken={
                    Boolean(artworkSrc) &&
                    brokenArtworkUrls.has(artworkSrc as string)
                  }
                  onArtworkError={handleArtworkError}
                  onOpenDuplicates={onOpenDuplicates}
                  onOpenReviewTrack={onOpenReviewTrack}
                  onRevealExportedFile={onRevealExportedFile}
                  onLookupTrack={onLookupTrack}
                  onRemoveTrack={onRemoveTrack}
                />
              );
            })}
          </ul>
        )}
      </div>
    </section>
  );
}
