import { useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  ArrowLeft,
  ArrowRightLeft,
  Check,
  ChevronDown,
  Copy,
  Download,
  FileSpreadsheet,
  FolderOpen,
  GripVertical,
  ListMusic,
  Music,
  Pencil,
  Plus,
  Search,
  Sparkles,
  Trash2,
  X,
} from "lucide-react";
import { toLocalAssetUrl } from "../../services/tauriBridge";
import type {
  AudioTrackItem,
  KeyFormat,
  LibraryIndexFormat,
  M3u8TargetMode,
  Playlist,
  PlaylistTrackInput,
  PlaylistTrackRef,
} from "../../types/track";
import { formatDuration } from "../../utils/format";
import { formatKeyBadge } from "../../utils/musicalKey";
import { AiPlaylistGeneratorModal } from "./AiPlaylistGeneratorModal";

interface PlaylistsViewProps {
  playlists: Playlist[];
  selectedPlaylistId: string | null;
  onSelectPlaylist: (id: string) => void;
  onCreatePlaylist: (name: string) => Promise<Playlist | null>;
  onRenamePlaylist: (id: string, name: string) => Promise<Playlist | null>;
  onDeletePlaylist: (id: string) => Promise<boolean>;
  onReorderPlaylists: (orderedIds: string[]) => Promise<boolean>;
  onRemoveTrack: (playlistId: string, trackEntryId: string) => Promise<boolean>;
  onReorderTracks: (
    playlistId: string,
    orderedTrackIds: string[],
  ) => Promise<boolean>;
  onTransferTrack: (
    sourcePlaylistId: string,
    targetPlaylistId: string,
    trackEntryId: string,
    copy: boolean,
  ) => Promise<boolean>;
  onCreateAndTransferTrack: (
    sourcePlaylistId: string,
    trackEntryId: string,
    newPlaylistName: string,
    copy: boolean,
  ) => Promise<void>;
  onExportM3u8: (options: {
    playlistId?: string | null;
    mode: M3u8TargetMode;
    chooseFolder?: boolean;
  }) => Promise<void>;
  onExportLibraryIndex: (format: LibraryIndexFormat) => Promise<void>;
  onCreateAiPlaylist: (
    name: string,
    description: string | undefined,
    tracks: PlaylistTrackInput[],
  ) => Promise<boolean>;
  libraryTracks: AudioTrackItem[];
  isExporting: boolean;
  proDjMode: boolean;
  keyFormat: KeyFormat;
  onGoToLibrary: () => void;
  onOpenSettings: () => void;
}

const frenchPlural = new Intl.PluralRules("fr-FR");

function formatTrackCount(count: number): string {
  return `${count} ${frenchPlural.select(count) === "one" ? "piste" : "pistes"}`;
}

function resolvePlaylistTrackArtwork(
  track: PlaylistTrackRef,
  libraryByPath: ReadonlyMap<string, AudioTrackItem>,
): string | undefined {
  if (track.localArtworkPath) return toLocalAssetUrl(track.localArtworkPath);
  if (track.artworkUrl) return track.artworkUrl;
  if (track.embeddedArtworkPath) {
    return toLocalAssetUrl(track.embeddedArtworkPath);
  }
  const libMatch = libraryByPath.get(track.filePath);
  if (!libMatch) return undefined;
  if (libMatch.localArtworkPath) {
    return toLocalAssetUrl(libMatch.localArtworkPath);
  }
  if (libMatch.metadata?.artworkUrl) return libMatch.metadata.artworkUrl;
  if (libMatch.embeddedArtworkPath) {
    return toLocalAssetUrl(libMatch.embeddedArtworkPath);
  }
  return undefined;
}

function moveItem<T>(list: T[], fromIndex: number, toIndex: number): T[] {
  const next = list.slice();
  const [moved] = next.splice(fromIndex, 1);
  if (moved === undefined) return list;
  next.splice(toIndex, 0, moved);
  return next;
}

interface TransferMenuState {
  trackId: string;
  anchorEl: HTMLElement;
}

export function PlaylistsView({
  playlists,
  selectedPlaylistId,
  onSelectPlaylist,
  onCreatePlaylist,
  onRenamePlaylist,
  onDeletePlaylist,
  onReorderPlaylists,
  onRemoveTrack,
  onReorderTracks,
  onTransferTrack,
  onCreateAndTransferTrack,
  onExportM3u8,
  onExportLibraryIndex,
  onCreateAiPlaylist,
  libraryTracks,
  isExporting,
  proDjMode,
  keyFormat,
  onGoToLibrary,
  onOpenSettings,
}: PlaylistsViewProps) {
  const [isCreating, setIsCreating] = useState(false);
  const [aiModalOpen, setAiModalOpen] = useState(false);
  const [newPlaylistName, setNewPlaylistName] = useState("");
  const [editingPlaylistId, setEditingPlaylistId] = useState<string | null>(
    null,
  );
  const [editingName, setEditingName] = useState("");
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);
  const [searchQuery, setSearchQuery] = useState("");
  const [exportMenuOpen, setExportMenuOpen] = useState(false);
  const [transferMenu, setTransferMenu] = useState<TransferMenuState | null>(
    null,
  );
  const [transferNewName, setTransferNewName] = useState("");
  const [brokenArtworkUrls, setBrokenArtworkUrls] = useState<Set<string>>(
    () => new Set(),
  );

  // Pointer-Events drag state (never interferes with OS file DragOverlay)
  const [draggingPlaylistId, setDraggingPlaylistId] = useState<string | null>(
    null,
  );
  const [playlistDropTargetId, setPlaylistDropTargetId] = useState<
    string | null
  >(null);
  const [draggingTrackId, setDraggingTrackId] = useState<string | null>(null);
  const [trackDropTargetId, setTrackDropTargetId] = useState<string | null>(
    null,
  );
  const [trackDropOntoPlaylistId, setTrackDropOntoPlaylistId] = useState<
    string | null
  >(null);

  const exportMenuRef = useRef<HTMLDivElement | null>(null);
  const transferPopoverRef = useRef<HTMLDivElement | null>(null);
  const newPlaylistInputRef = useRef<HTMLInputElement | null>(null);
  const renameInputRef = useRef<HTMLInputElement | null>(null);
  const activeDragCleanupRef = useRef<(() => void) | null>(null);

  useEffect(() => {
    return () => {
      activeDragCleanupRef.current?.();
      activeDragCleanupRef.current = null;
    };
  }, []);

  const selectedPlaylist = useMemo(
    () =>
      playlists.find((p) => p.id === selectedPlaylistId) ?? playlists[0] ?? null,
    [playlists, selectedPlaylistId],
  );

  const libraryByPath = useMemo(() => {
    const map = new Map<string, AudioTrackItem>();
    for (const t of libraryTracks) {
      map.set(t.sourcePath, t);
      if (t.exportedPath) map.set(t.exportedPath, t);
    }
    return map;
  }, [libraryTracks]);

  const filteredTracks = useMemo(() => {
    if (!selectedPlaylist) return [];
    const q = searchQuery.trim().toLowerCase();
    if (!q) return selectedPlaylist.tracks;
    return selectedPlaylist.tracks.filter(
      (track) =>
        track.title.toLowerCase().includes(q) ||
        track.artist.toLowerCase().includes(q) ||
        track.album.toLowerCase().includes(q) ||
        track.format.toLowerCase().includes(q),
    );
  }, [selectedPlaylist, searchQuery]);

  const totalDurationSecs = useMemo(() => {
    if (!selectedPlaylist) return 0;
    return selectedPlaylist.tracks.reduce(
      (acc, track) => acc + (track.durationSecs ?? 0),
      0,
    );
  }, [selectedPlaylist]);

  const coverArtwork = useMemo(() => {
    if (!selectedPlaylist) return undefined;
    for (const track of selectedPlaylist.tracks) {
      const src = resolvePlaylistTrackArtwork(track, libraryByPath);
      if (src && !brokenArtworkUrls.has(src)) return src;
    }
    return undefined;
  }, [selectedPlaylist, libraryByPath, brokenArtworkUrls]);

  const canReorderTracks = searchQuery.trim().length === 0;

  useEffect(() => {
    if (isCreating) newPlaylistInputRef.current?.focus();
  }, [isCreating]);

  useEffect(() => {
    if (editingPlaylistId) {
      renameInputRef.current?.focus();
      renameInputRef.current?.select();
    }
  }, [editingPlaylistId]);

  useEffect(() => {
    if (!exportMenuOpen) return;
    const onPointerDown = (event: MouseEvent) => {
      if (
        exportMenuRef.current &&
        !exportMenuRef.current.contains(event.target as Node)
      ) {
        setExportMenuOpen(false);
      }
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") setExportMenuOpen(false);
    };
    window.addEventListener("mousedown", onPointerDown);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("mousedown", onPointerDown);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [exportMenuOpen]);

  useEffect(() => {
    if (!transferMenu) return;
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target as Node;
      if (
        transferPopoverRef.current &&
        !transferPopoverRef.current.contains(target) &&
        !transferMenu.anchorEl.contains(target)
      ) {
        setTransferMenu(null);
      }
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") setTransferMenu(null);
    };
    const onScroll = (event: Event) => {
      if (
        transferPopoverRef.current &&
        transferPopoverRef.current.contains(event.target as Node)
      ) {
        return;
      }
      setTransferMenu(null);
    };
    const onResize = () => setTransferMenu(null);
    window.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("scroll", onScroll, true);
    window.addEventListener("resize", onResize);
    return () => {
      window.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("resize", onResize);
    };
  }, [transferMenu]);

  const handleArtworkError = (src: string) => {
    setBrokenArtworkUrls((prev) => {
      if (prev.has(src)) return prev;
      const next = new Set(prev);
      next.add(src);
      return next;
    });
  };

  const handleCreateSubmit = async (event: React.FormEvent) => {
    event.preventDefault();
    const cleaned = newPlaylistName.trim();
    if (!cleaned) return;
    const created = await onCreatePlaylist(cleaned);
    if (created) {
      setNewPlaylistName("");
      setIsCreating(false);
    }
  };

  const handleRenameSubmit = async (playlistId: string) => {
    const cleaned = editingName.trim();
    setEditingPlaylistId(null);
    if (!cleaned) return;
    const current = playlists.find((p) => p.id === playlistId);
    if (current && current.name === cleaned) return;
    await onRenamePlaylist(playlistId, cleaned);
  };

  // Pointer-Events drag for reordering playlists
  const handlePlaylistDragStart = (
    event: React.PointerEvent<HTMLButtonElement>,
    sourceId: string,
  ) => {
    if (event.button !== 0 || playlists.length < 2) return;
    event.stopPropagation();
    activeDragCleanupRef.current?.();
    const startY = event.clientY;
    let active = false;
    let latestTargetId: string | null = null;

    const cleanup = () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onCancel);
      window.removeEventListener("blur", onCancel);
      setDraggingPlaylistId(null);
      setPlaylistDropTargetId(null);
      if (activeDragCleanupRef.current === cleanup) {
        activeDragCleanupRef.current = null;
      }
    };

    const onMove = (moveEvent: PointerEvent) => {
      if (!active && Math.abs(moveEvent.clientY - startY) < 6) return;
      if (!active) {
        active = true;
        setDraggingPlaylistId(sourceId);
      }
      const el = document.elementFromPoint(
        moveEvent.clientX,
        moveEvent.clientY,
      );
      const item = el?.closest<HTMLElement>("[data-playlist-item-id]");
      const targetId = item?.dataset.playlistItemId ?? null;
      latestTargetId = targetId && targetId !== sourceId ? targetId : null;
      setPlaylistDropTargetId(latestTargetId);
    };

    const onCancel = () => {
      cleanup();
    };

    const onUp = () => {
      cleanup();

      if (active && latestTargetId && latestTargetId !== sourceId) {
        const fromIdx = playlists.findIndex((p) => p.id === sourceId);
        const toIdx = playlists.findIndex((p) => p.id === latestTargetId);
        if (fromIdx !== -1 && toIdx !== -1) {
          const reordered = moveItem(playlists, fromIdx, toIdx).map((p) => p.id);
          void onReorderPlaylists(reordered);
        }
      }
    };

    activeDragCleanupRef.current = cleanup;
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onCancel);
    window.addEventListener("blur", onCancel);
  };

  // Pointer-Events drag for reordering tracks OR moving a track onto a playlist in left column
  const handleTrackDragStart = (
    event: React.PointerEvent<HTMLButtonElement>,
    sourceTrackId: string,
  ) => {
    if (event.button !== 0 || !selectedPlaylist) return;
    event.stopPropagation();
    activeDragCleanupRef.current?.();
    const startX = event.clientX;
    const startY = event.clientY;
    let active = false;
    let latestTrackTarget: string | null = null;
    let latestPlaylistTarget: string | null = null;

    const cleanup = () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onCancel);
      window.removeEventListener("blur", onCancel);
      setDraggingTrackId(null);
      setTrackDropTargetId(null);
      setTrackDropOntoPlaylistId(null);
      if (activeDragCleanupRef.current === cleanup) {
        activeDragCleanupRef.current = null;
      }
    };

    const onMove = (moveEvent: PointerEvent) => {
      const dist = Math.hypot(
        moveEvent.clientX - startX,
        moveEvent.clientY - startY,
      );
      if (!active && dist < 6) return;
      if (!active) {
        active = true;
        setDraggingTrackId(sourceTrackId);
      }
      const el = document.elementFromPoint(
        moveEvent.clientX,
        moveEvent.clientY,
      );
      const playlistDropEl = el?.closest<HTMLElement>("[data-playlist-drop-id]");
      const dropPlaylistId = playlistDropEl?.dataset.playlistDropId ?? null;
      if (dropPlaylistId && dropPlaylistId !== selectedPlaylist.id) {
        latestPlaylistTarget = dropPlaylistId;
        latestTrackTarget = null;
        setTrackDropOntoPlaylistId(dropPlaylistId);
        setTrackDropTargetId(null);
        return;
      }

      latestPlaylistTarget = null;
      setTrackDropOntoPlaylistId(null);

      if (canReorderTracks) {
        const trackRow = el?.closest<HTMLElement>("[data-track-row-id]");
        const targetTrackId = trackRow?.dataset.trackRowId ?? null;
        latestTrackTarget =
          targetTrackId && targetTrackId !== sourceTrackId
            ? targetTrackId
            : null;
        setTrackDropTargetId(latestTrackTarget);
      }
    };

    const onCancel = () => {
      cleanup();
    };

    const onUp = () => {
      cleanup();

      if (!active) return;

      if (latestPlaylistTarget && latestPlaylistTarget !== selectedPlaylist.id) {
        void onTransferTrack(
          selectedPlaylist.id,
          latestPlaylistTarget,
          sourceTrackId,
          false,
        );
        return;
      }

      if (
        canReorderTracks &&
        latestTrackTarget &&
        latestTrackTarget !== sourceTrackId
      ) {
        const fromIdx = selectedPlaylist.tracks.findIndex(
          (t) => t.id === sourceTrackId,
        );
        const toIdx = selectedPlaylist.tracks.findIndex(
          (t) => t.id === latestTrackTarget,
        );
        if (fromIdx !== -1 && toIdx !== -1) {
          const reorderedIds = moveItem(
            selectedPlaylist.tracks,
            fromIdx,
            toIdx,
          ).map((t) => t.id);
          void onReorderTracks(selectedPlaylist.id, reorderedIds);
        }
      }
    };

    activeDragCleanupRef.current = cleanup;
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onCancel);
    window.addEventListener("blur", onCancel);
  };

  const otherPlaylists = selectedPlaylist
    ? playlists.filter((p) => p.id !== selectedPlaylist.id)
    : [];

  const transferAnchorRect = transferMenu?.anchorEl.getBoundingClientRect();
  const transferEstimatedHeight = Math.min(280, 118 + otherPlaylists.length * 36);
  const transferOpenUp = transferAnchorRect
    ? window.innerHeight - transferAnchorRect.bottom < transferEstimatedHeight + 8 &&
      transferAnchorRect.top > transferEstimatedHeight
    : false;
  const transferPopoverTop = transferAnchorRect
    ? transferOpenUp
      ? Math.max(8, transferAnchorRect.top - transferEstimatedHeight - 6)
      : Math.min(
          window.innerHeight - transferEstimatedHeight - 8,
          Math.max(8, transferAnchorRect.bottom + 6),
        )
    : 0;
  const transferPopoverLeft = transferAnchorRect
    ? Math.max(8, Math.min(window.innerWidth - 272, transferAnchorRect.right - 264))
    : 0;

  return (
    <div className="flex min-h-0 flex-1 gap-3.5">
      {/* Left Column: Playlists list */}
      <section className="content-surface flex w-[268px] shrink-0 flex-col overflow-hidden rounded-[24px] p-3 lg:w-[296px]">
        <div className="flex items-center justify-between gap-2 px-1.5 pb-2.5 pt-0.5">
          <div className="flex min-w-0 items-center gap-2">
            <h3 className="truncate text-[14px] font-semibold tracking-[-0.02em] text-primary">
              Mes playlists
            </h3>
            <span className="numeric-tabular shrink-0 rounded-full border border-[var(--content-border)] bg-[var(--content-card-bg)] px-2 py-0.5 text-[10.5px] font-semibold text-secondary">
              {playlists.length}
            </span>
          </div>
          <button
            type="button"
            onClick={() => {
              setIsCreating(true);
              setConfirmDeleteId(null);
            }}
            className="liquid-glass-pill inline-flex shrink-0 cursor-pointer items-center gap-1 whitespace-nowrap rounded-full px-2.5 py-1 text-[11.5px] font-medium text-primary"
          >
            <Plus className="h-3.5 w-3.5 text-sky-400" strokeWidth={2.1} />
            <span>Nouvelle</span>
          </button>
        </div>

        {isCreating && (
          <form
            onSubmit={(e) => void handleCreateSubmit(e)}
            className="mb-2 flex flex-col gap-1.5 rounded-[14px] border border-[var(--content-border)] bg-[var(--content-card-bg)] p-2"
          >
            <input
              ref={newPlaylistInputRef}
              type="text"
              value={newPlaylistName}
              onChange={(e) => setNewPlaylistName(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Escape") {
                  setIsCreating(false);
                  setNewPlaylistName("");
                }
              }}
              placeholder="Nom de la playlist…"
              aria-label="Nom de la nouvelle playlist"
              className="w-full rounded-[10px] border border-[var(--content-border)] bg-[var(--content-bg)] px-2.5 py-1.5 text-[12.5px] text-primary placeholder:text-muted focus:border-sky-400/60 focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/40"
            />
            <div className="flex items-center justify-end gap-1.5">
              <button
                type="button"
                onClick={() => {
                  setIsCreating(false);
                  setNewPlaylistName("");
                }}
                className="cursor-pointer whitespace-nowrap rounded-[8px] px-2.5 py-1 text-[11.5px] font-medium text-secondary hover:bg-[var(--content-card-hover)] hover:text-primary"
              >
                Annuler
              </button>
              <button
                type="submit"
                disabled={newPlaylistName.trim().length === 0}
                className="liquid-glass-primary inline-flex cursor-pointer items-center gap-1 whitespace-nowrap rounded-[8px] px-2.5 py-1 text-[11.5px] font-semibold disabled:cursor-not-allowed disabled:opacity-45"
              >
                <Check className="h-3 w-3" strokeWidth={2.2} />
                <span>Créer</span>
              </button>
            </div>
          </form>
        )}

        <div className="custom-scrollbar min-h-0 flex-1 overflow-y-auto px-0.5">
          {playlists.length === 0 && !isCreating ? (
            <div className="flex h-full flex-col items-center justify-center px-3 py-8 text-center">
              <div className="mb-3 flex h-11 w-11 items-center justify-center rounded-[14px] border border-[var(--content-border)] bg-[var(--content-card-bg)]">
                <ListMusic className="h-5 w-5 text-sky-400" strokeWidth={1.85} />
              </div>
              <p className="text-[13px] font-medium text-primary">
                Aucune playlist
              </p>
              <p className="mt-1 max-w-[200px] text-[11.5px] leading-relaxed text-muted">
                Créez une playlist pour organiser vos sets et exporter en{" "}
                <span className="font-mono text-secondary">.m3u8</span>.
              </p>
            </div>
          ) : (
            <ul className="space-y-1">
              {playlists.map((playlist) => {
                const isSelected = selectedPlaylist?.id === playlist.id;
                const isEditing = editingPlaylistId === playlist.id;
                const isConfirmingDelete = confirmDeleteId === playlist.id;
                const isBeingDragged = draggingPlaylistId === playlist.id;
                const isPlaylistDropTarget =
                  playlistDropTargetId === playlist.id;
                const isTrackDropTarget =
                  trackDropOntoPlaylistId === playlist.id;

                return (
                  <li
                    key={playlist.id}
                    data-playlist-item-id={playlist.id}
                    data-playlist-drop-id={playlist.id}
                    className={`group relative rounded-[14px] border transition-colors ${
                      isTrackDropTarget
                        ? "border-sky-400/70 bg-sky-500/18"
                        : isPlaylistDropTarget
                          ? "border-sky-400/60 bg-sky-500/12"
                          : isSelected
                            ? "liquid-glass-active"
                            : "border-transparent hover:bg-[var(--content-card-hover)]"
                    } ${isBeingDragged ? "opacity-55" : ""}`}
                  >
                    {isEditing ? (
                      <form
                        onSubmit={(e) => {
                          e.preventDefault();
                          void handleRenameSubmit(playlist.id);
                        }}
                        className="flex items-center gap-1.5 p-2"
                      >
                        <input
                          ref={renameInputRef}
                          type="text"
                          value={editingName}
                          onChange={(e) => setEditingName(e.target.value)}
                          onBlur={() => void handleRenameSubmit(playlist.id)}
                          onKeyDown={(e) => {
                            if (e.key === "Escape") {
                              setEditingPlaylistId(null);
                            }
                          }}
                          aria-label="Renommer la playlist"
                          className="min-w-0 flex-1 rounded-[8px] border border-[var(--content-border)] bg-[var(--content-bg)] px-2 py-1 text-[12.5px] font-medium text-primary focus:border-sky-400/60 focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/40"
                        />
                      </form>
                    ) : isConfirmingDelete ? (
                      <div className="flex flex-col gap-2 p-2.5">
                        <p className="text-[11.5px] font-medium text-primary">
                          Supprimer « {playlist.name} » ?
                        </p>
                        <div className="flex items-center justify-end gap-1.5">
                          <button
                            type="button"
                            onClick={() => setConfirmDeleteId(null)}
                            className="cursor-pointer whitespace-nowrap rounded-[8px] px-2.5 py-1 text-[11px] font-medium text-secondary hover:bg-[var(--content-card-hover)] hover:text-primary"
                          >
                            Annuler
                          </button>
                          <button
                            type="button"
                            onClick={() => {
                              setConfirmDeleteId(null);
                              void onDeletePlaylist(playlist.id);
                            }}
                            className="btn-semantic-danger inline-flex cursor-pointer items-center gap-1 whitespace-nowrap rounded-[8px] px-2.5 py-1 text-[11px] font-semibold"
                          >
                            <Trash2 className="h-3 w-3" />
                            <span>Supprimer</span>
                          </button>
                        </div>
                      </div>
                    ) : (
                      <div className="flex items-center gap-1.5 px-2 py-2">
                        <button
                          type="button"
                          onPointerDown={(e) =>
                            handlePlaylistDragStart(e, playlist.id)
                          }
                          title="Glisser pour réordonner"
                          aria-label={`Réordonner ${playlist.name}`}
                          className="flex h-6 w-5 shrink-0 cursor-grab items-center justify-center rounded-[6px] text-muted opacity-50 transition-opacity hover:opacity-100 active:cursor-grabbing"
                        >
                          <GripVertical className="h-3.5 w-3.5" />
                        </button>

                        <button
                          type="button"
                          onClick={() => onSelectPlaylist(playlist.id)}
                          className="flex min-w-0 flex-1 cursor-pointer flex-col items-start rounded-[8px] text-left"
                        >
                          <span className="w-full truncate text-[13px] font-medium text-primary">
                            {playlist.name}
                          </span>
                          <span className="numeric-tabular text-[11px] text-muted">
                            {formatTrackCount(playlist.tracks.length)}
                            {isTrackDropTarget ? " · Déposer ici" : ""}
                          </span>
                        </button>

                        <div className="flex shrink-0 items-center gap-0.5 opacity-0 transition-opacity group-hover:opacity-100 group-focus-within:opacity-100">
                          <button
                            type="button"
                            onClick={() => {
                              setConfirmDeleteId(null);
                              setEditingPlaylistId(playlist.id);
                              setEditingName(playlist.name);
                            }}
                            title="Renommer"
                            aria-label={`Renommer ${playlist.name}`}
                            className="flex h-6 w-6 cursor-pointer items-center justify-center rounded-full text-secondary transition-colors hover:bg-white/10 hover:text-primary"
                          >
                            <Pencil className="h-3 w-3" />
                          </button>
                          <button
                            type="button"
                            onClick={() => {
                              setEditingPlaylistId(null);
                              setConfirmDeleteId(playlist.id);
                            }}
                            title="Supprimer"
                            aria-label={`Supprimer ${playlist.name}`}
                            className="flex h-6 w-6 cursor-pointer items-center justify-center rounded-full text-muted transition-colors hover:bg-rose-500/15 hover:text-rose-400"
                          >
                            <Trash2 className="h-3 w-3" />
                          </button>
                        </div>
                      </div>
                    )}
                  </li>
                );
              })}
            </ul>
          )}
        </div>

        {playlists.length > 0 && (
          <p className="mt-2 border-t border-[var(--content-divider)] px-2 pt-2 text-[11px] leading-snug text-muted">
            Astuce : glissez une piste ici pour la déplacer vers une autre
            playlist.
          </p>
        )}
      </section>

      {/* Right Column: Selected Playlist Content */}
      <section className="content-surface flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden rounded-[24px]">
        {!selectedPlaylist ? (
          <div className="flex flex-1 flex-col items-center justify-center p-8 text-center">
            <div className="liquid-glass-pill mb-4 flex h-16 w-16 items-center justify-center rounded-[20px]">
              <ListMusic className="h-7 w-7 text-sky-400" strokeWidth={1.8} />
            </div>
            <h3 className="text-[18px] font-semibold tracking-[-0.02em] text-primary">
              Créez votre première playlist
            </h3>
            <p className="mt-1.5 max-w-[44ch] text-[13px] leading-relaxed text-secondary">
              Organisez vos pistes par glisser-déposer et exportez des fichiers{" "}
              <span className="font-mono text-primary">.m3u8</span> propres pour
              iTunes, Musique (macOS) ou Sony PSP.
            </p>
            <div className="mt-5 flex flex-wrap items-center justify-center gap-2.5">
              <button
                type="button"
                onClick={() => setIsCreating(true)}
                className="liquid-glass-primary inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-5 py-2.5 text-[13px] font-semibold transition-transform active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50"
              >
                <Plus className="h-4 w-4" strokeWidth={2.2} />
                <span>Nouvelle playlist</span>
              </button>
              <button
                type="button"
                onClick={() => setAiModalOpen(true)}
                className="liquid-glass-pill inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-4 py-2.5 text-[13px] font-medium text-primary transition-transform active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50"
              >
                <Sparkles className="h-4 w-4 text-sky-400" strokeWidth={2} />
                <span>Générer avec l&apos;IA</span>
              </button>
            </div>
          </div>
        ) : (
          <>
            {/* Playlist Header */}
            <div className="flex flex-wrap items-center justify-between gap-4 border-b border-[var(--content-divider)] px-5 py-4">
              <div className="flex min-w-0 items-center gap-3.5">
                <div className="flex h-16 w-16 shrink-0 items-center justify-center overflow-hidden rounded-[12px] border border-[var(--content-border)] bg-[var(--content-card-bg)] shadow-sm">
                  {coverArtwork ? (
                    <img
                      src={coverArtwork}
                      alt={selectedPlaylist.name}
                      onError={() => handleArtworkError(coverArtwork)}
                      className="h-full w-full object-cover"
                    />
                  ) : (
                    <ListMusic
                      className="h-7 w-7 text-sky-400"
                      strokeWidth={1.8}
                    />
                  )}
                </div>

                <div className="min-w-0">
                  <div className="flex items-center gap-2">
                    <h3 className="truncate text-[19px] font-semibold tracking-[-0.02em] text-primary">
                      {selectedPlaylist.name}
                    </h3>
                    <button
                      type="button"
                      onClick={() => {
                        setEditingPlaylistId(selectedPlaylist.id);
                        setEditingName(selectedPlaylist.name);
                      }}
                      title="Renommer la playlist"
                      aria-label="Renommer la playlist sélectionnée"
                      className="flex h-6 w-6 shrink-0 cursor-pointer items-center justify-center rounded-full text-muted transition-colors hover:bg-[var(--content-card-hover)] hover:text-primary"
                    >
                      <Pencil className="h-3.5 w-3.5" />
                    </button>
                  </div>
                  <p className="numeric-tabular mt-0.5 text-[12px] text-secondary">
                    {formatTrackCount(selectedPlaylist.tracks.length)}
                    {totalDurationSecs > 0
                      ? ` · ${formatDuration(totalDurationSecs)}`
                      : ""}
                  </p>
                </div>
              </div>

              <div className="flex flex-wrap items-center gap-2">
                <div className="flex min-w-[180px] items-center gap-2 rounded-full border border-[var(--content-border)] bg-[var(--content-card-bg)] px-3 py-1.5 focus-within:ring-2 focus-within:ring-[var(--accent-primary)]/40">
                  <Search className="h-3.5 w-3.5 shrink-0 text-muted" />
                  <input
                    type="text"
                    value={searchQuery}
                    onChange={(e) => setSearchQuery(e.target.value)}
                    placeholder="Filtrer dans la playlist…"
                    className="w-full bg-transparent text-[12px] text-primary placeholder:text-muted focus:outline-none"
                  />
                  {searchQuery && (
                    <button
                      type="button"
                      onClick={() => setSearchQuery("")}
                      aria-label="Effacer le filtre"
                      className="cursor-pointer text-muted hover:text-primary"
                    >
                      <X className="h-3.5 w-3.5" />
                    </button>
                  )}
                </div>

                <button
                  type="button"
                  onClick={() => setAiModalOpen(true)}
                  className="liquid-glass-pill inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3.5 py-2 text-[12px] font-medium text-primary transition-transform active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50"
                >
                  <Sparkles className="h-3.5 w-3.5 text-sky-400" strokeWidth={2} />
                  <span>Générer avec l&apos;IA</span>
                </button>

                <div ref={exportMenuRef} className="relative">
                  <button
                    type="button"
                    disabled={isExporting}
                    onClick={() => setExportMenuOpen((prev) => !prev)}
                    aria-haspopup="menu"
                    aria-expanded={exportMenuOpen}
                    className="liquid-glass-primary inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3.5 py-2 text-[12px] font-semibold disabled:cursor-wait disabled:opacity-60"
                  >
                    <Download className="h-3.5 w-3.5" strokeWidth={2} />
                    <span>Exporter .m3u8</span>
                    <ChevronDown
                      className={`h-3.5 w-3.5 transition-transform duration-150 ${
                        exportMenuOpen ? "rotate-180" : ""
                      }`}
                    />
                  </button>

                  {exportMenuOpen && (
                    <div
                      role="menu"
                      aria-label="Options d'export .m3u8 et index"
                      className="modal-surface origin-top-right absolute right-0 top-full z-40 mt-1.5 w-[268px] rounded-[16px] p-1.5"
                    >
                      <button
                        type="button"
                        role="menuitem"
                        onClick={() => {
                          setExportMenuOpen(false);
                          void onExportM3u8({
                            playlistId: selectedPlaylist.id,
                            mode: "itunes_music",
                          });
                        }}
                        className="flex w-full cursor-pointer flex-col items-start rounded-[10px] px-3 py-2 text-left transition-colors hover:bg-[var(--content-card-hover)]"
                      >
                        <span className="whitespace-nowrap text-[12px] font-semibold text-primary">
                          iTunes / Musique (.m3u8)
                        </span>
                        <span className="text-[11px] text-muted">
                          Chemins absolus UTF-8
                        </span>
                      </button>

                      <button
                        type="button"
                        role="menuitem"
                        onClick={() => {
                          setExportMenuOpen(false);
                          void onExportM3u8({
                            playlistId: selectedPlaylist.id,
                            mode: "psp_relative",
                          });
                        }}
                        className="flex w-full cursor-pointer flex-col items-start rounded-[10px] px-3 py-2 text-left transition-colors hover:bg-[var(--content-card-hover)]"
                      >
                        <span className="whitespace-nowrap text-[12px] font-semibold text-primary">
                          Sony PSP / Relatif (.m3u8)
                        </span>
                        <span className="text-[11px] text-muted">
                          Chemins relatifs FAT32 (../MUSIC/)
                        </span>
                      </button>

                      <div className="my-1 border-t border-[var(--content-divider)]" />

                      <button
                        type="button"
                        role="menuitem"
                        onClick={() => {
                          setExportMenuOpen(false);
                          void onExportM3u8({
                            playlistId: selectedPlaylist.id,
                            mode: "itunes_music",
                            chooseFolder: true,
                          });
                        }}
                        className="flex w-full cursor-pointer items-center gap-2 rounded-[10px] px-3 py-1.5 text-left text-[12px] font-medium text-secondary transition-colors hover:bg-[var(--content-card-hover)] hover:text-primary"
                      >
                        <FolderOpen className="h-3.5 w-3.5 shrink-0 text-sky-400" />
                        <span className="whitespace-nowrap">
                          Choisir un dossier… (iTunes)
                        </span>
                      </button>

                      <button
                        type="button"
                        role="menuitem"
                        onClick={() => {
                          setExportMenuOpen(false);
                          void onExportM3u8({
                            playlistId: selectedPlaylist.id,
                            mode: "psp_relative",
                            chooseFolder: true,
                          });
                        }}
                        className="flex w-full cursor-pointer items-center gap-2 rounded-[10px] px-3 py-1.5 text-left text-[12px] font-medium text-secondary transition-colors hover:bg-[var(--content-card-hover)] hover:text-primary"
                      >
                        <FolderOpen className="h-3.5 w-3.5 shrink-0 text-indigo-400" />
                        <span className="whitespace-nowrap">
                          Choisir un dossier… (PSP)
                        </span>
                      </button>

                      {playlists.length > 1 && (
                        <>
                          <div className="my-1 border-t border-[var(--content-divider)]" />
                          <button
                            type="button"
                            role="menuitem"
                            onClick={() => {
                              setExportMenuOpen(false);
                              void onExportM3u8({
                                playlistId: null,
                                mode: "itunes_music",
                              });
                            }}
                            className="flex w-full cursor-pointer items-center gap-2 rounded-[10px] px-3 py-1.5 text-left text-[12px] font-medium text-primary transition-colors hover:bg-[var(--content-card-hover)]"
                          >
                            <Download className="h-3.5 w-3.5 shrink-0 text-sky-400" />
                            <span className="whitespace-nowrap">
                              Tout exporter ({playlists.length} playlists)
                            </span>
                          </button>
                        </>
                      )}

                      {libraryTracks.length > 0 && (
                        <>
                          <div className="my-1 border-t border-[var(--content-divider)]" />
                          <div className="px-3 pb-1 pt-0.5 text-[10px] font-semibold uppercase tracking-[0.1em] text-muted">
                            Index bibliothèque (MCP)
                          </div>
                          <button
                            type="button"
                            role="menuitem"
                            onClick={() => {
                              setExportMenuOpen(false);
                              void onExportLibraryIndex("json");
                            }}
                            className="flex w-full cursor-pointer items-center gap-2 rounded-[10px] px-3 py-1.5 text-left text-[12px] font-medium text-secondary transition-colors hover:bg-[var(--content-card-hover)] hover:text-primary"
                          >
                            <FileSpreadsheet className="h-3.5 w-3.5 shrink-0 text-emerald-400" />
                            <span className="whitespace-nowrap">
                              Exporter l&apos;index JSON
                            </span>
                          </button>
                          <button
                            type="button"
                            role="menuitem"
                            onClick={() => {
                              setExportMenuOpen(false);
                              void onExportLibraryIndex("csv");
                            }}
                            className="flex w-full cursor-pointer items-center gap-2 rounded-[10px] px-3 py-1.5 text-left text-[12px] font-medium text-secondary transition-colors hover:bg-[var(--content-card-hover)] hover:text-primary"
                          >
                            <FileSpreadsheet className="h-3.5 w-3.5 shrink-0 text-amber-400" />
                            <span className="whitespace-nowrap">
                              Exporter l&apos;index CSV
                            </span>
                          </button>
                        </>
                      )}
                    </div>
                  )}
                </div>
              </div>
            </div>

            {/* Track Table Header */}
            <div
              className={`grid items-center gap-3 border-b border-[var(--content-divider)] px-5 py-2 text-[10.5px] font-semibold uppercase tracking-[0.12em] text-muted ${
                proDjMode
                  ? "grid-cols-[44px_minmax(0,1fr)_110px_60px_62px_62px_72px]"
                  : "grid-cols-[44px_minmax(0,1fr)_120px_64px_72px]"
              }`}
            >
              <span className="text-center">#</span>
              <span>Titre &amp; artiste</span>
              <span>Album</span>
              {proDjMode && <span className="text-right">BPM</span>}
              {proDjMode && <span className="text-center">Key</span>}
              <span className="text-right">Durée</span>
              <span className="text-right">Actions</span>
            </div>

            {/* Track Rows */}
            <div className="custom-scrollbar min-h-0 flex-1 overflow-y-auto px-2.5 py-2">
              {selectedPlaylist.tracks.length === 0 ? (
                <div className="flex h-full flex-col items-center justify-center px-6 py-12 text-center">
                  <div className="mb-3 flex h-12 w-12 items-center justify-center rounded-[14px] border border-[var(--content-border)] bg-[var(--content-card-bg)]">
                    <Music className="h-5 w-5 text-sky-400" strokeWidth={1.85} />
                  </div>
                  <p className="text-[14px] font-medium text-primary">
                    Cette playlist est vide
                  </p>
                  <p className="mt-1 max-w-[40ch] text-[12px] text-muted">
                    Ajoutez des morceaux depuis la Bibliothèque audio à l&apos;aide
                    du bouton « Ajouter à une playlist ».
                  </p>
                  <button
                    type="button"
                    onClick={onGoToLibrary}
                    className="liquid-glass-pill mt-4 inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-4 py-2 text-[12px] font-medium text-primary"
                  >
                    <ArrowLeft className="h-3.5 w-3.5 text-sky-400" />
                    <span>Aller à la Bibliothèque</span>
                  </button>
                </div>
              ) : filteredTracks.length === 0 ? (
                <div className="flex h-40 items-center justify-center text-[13px] text-muted">
                  Aucune piste ne correspond à « {searchQuery} ».
                </div>
              ) : (
                <ul className="space-y-0.5">
                  {filteredTracks.map((track, index) => {
                    const artworkSrc = resolvePlaylistTrackArtwork(
                      track,
                      libraryByPath,
                    );
                    const canShowImage =
                      Boolean(artworkSrc) &&
                      !brokenArtworkUrls.has(artworkSrc as string);
                    const keyLabel = formatKeyBadge(
                      track.initialKey,
                      keyFormat,
                    );
                    const isDragged = draggingTrackId === track.id;
                    const isDropTarget = trackDropTargetId === track.id;

                    return (
                      <li
                        key={track.id}
                        data-track-row-id={track.id}
                        className={`group grid items-center gap-3 rounded-[12px] border px-2.5 py-2 transition-colors ${
                          proDjMode
                            ? "grid-cols-[44px_minmax(0,1fr)_110px_60px_62px_62px_72px]"
                            : "grid-cols-[44px_minmax(0,1fr)_120px_64px_72px]"
                        } ${
                          isDropTarget
                            ? "border-sky-400/60 bg-sky-500/12"
                            : "border-transparent hover:bg-[var(--content-card-hover)]"
                        } ${isDragged ? "opacity-45" : ""}`}
                      >
                        <div className="flex items-center justify-center gap-0.5">
                          <button
                            type="button"
                            onPointerDown={(e) =>
                              handleTrackDragStart(e, track.id)
                            }
                            title={
                              canReorderTracks
                                ? "Glisser pour réordonner ou déplacer vers une playlist"
                                : "Glisser vers une playlist à gauche"
                            }
                            aria-label={`Déplacer ${track.title}`}
                            className="flex h-6 w-4 shrink-0 cursor-grab items-center justify-center rounded-[4px] text-muted opacity-40 transition-opacity hover:opacity-100 active:cursor-grabbing"
                          >
                            <GripVertical className="h-3.5 w-3.5" />
                          </button>
                          <span className="numeric-tabular w-5 text-center text-[11.5px] font-medium text-muted">
                            {index + 1}
                          </span>
                        </div>

                        <div className="flex min-w-0 items-center gap-3">
                          <div className="flex h-10 w-10 shrink-0 items-center justify-center overflow-hidden rounded-[8px] border border-[var(--content-border)] bg-[var(--content-card-bg)]">
                            {canShowImage && artworkSrc ? (
                              <img
                                src={artworkSrc}
                                alt={track.album || track.title}
                                loading="lazy"
                                decoding="async"
                                onError={() => handleArtworkError(artworkSrc)}
                                className="h-full w-full object-cover"
                              />
                            ) : (
                              <Music
                                className="h-4 w-4 text-sky-400"
                                strokeWidth={1.85}
                              />
                            )}
                          </div>

                          <div className="min-w-0 flex-1">
                            <p
                              className="truncate text-[13px] font-medium text-primary"
                              title={track.filePath}
                            >
                              {track.title}
                            </p>
                            <p className="truncate text-[11.5px] text-secondary">
                              {track.artist}
                              {track.format ? ` · ${track.format}` : ""}
                            </p>
                          </div>
                        </div>

                        <span className="truncate text-[12px] text-secondary">
                          {track.album || "—"}
                        </span>

                        {proDjMode && (
                          <span className="numeric-tabular text-right text-[12px] text-secondary">
                            {track.bpm ? track.bpm : "—"}
                          </span>
                        )}

                        {proDjMode && (
                          <div className="flex justify-center">
                            {keyLabel ? (
                              <span className="numeric-tabular rounded-full border border-[var(--content-border)] bg-[var(--content-card-bg)] px-2 py-0.5 text-[10.5px] font-semibold text-primary">
                                {keyLabel}
                              </span>
                            ) : (
                              <span className="text-[12px] text-muted">—</span>
                            )}
                          </div>
                        )}

                        <span className="numeric-tabular text-right text-[12px] text-secondary">
                          {track.durationSecs
                            ? formatDuration(track.durationSecs)
                            : "—"}
                        </span>

                        <div className="flex items-center justify-end gap-1">
                          <button
                            type="button"
                            onClick={(e) => {
                              const anchorEl = e.currentTarget;
                              setTransferNewName("");
                              setTransferMenu((prev) =>
                                prev?.trackId === track.id
                                  ? null
                                  : { trackId: track.id, anchorEl },
                              );
                            }}
                            title="Déplacer ou copier vers une autre playlist"
                            aria-label={`Transférer ${track.title} vers une autre playlist`}
                            className="flex h-7 w-7 cursor-pointer items-center justify-center rounded-full border border-[var(--content-border)] bg-[var(--content-card-bg)] text-secondary transition-colors hover:bg-[var(--content-card-hover)] hover:text-primary"
                          >
                            <ArrowRightLeft className="h-3.5 w-3.5" />
                          </button>

                          <button
                            type="button"
                            onClick={() =>
                              void onRemoveTrack(selectedPlaylist.id, track.id)
                            }
                            title="Retirer de la playlist"
                            aria-label={`Retirer ${track.title} de la playlist`}
                            className="flex h-7 w-7 cursor-pointer items-center justify-center rounded-full text-muted opacity-60 transition-all hover:bg-rose-500/15 hover:text-rose-400 hover:opacity-100"
                          >
                            <X className="h-3.5 w-3.5" />
                          </button>
                        </div>
                      </li>
                    );
                  })}
                </ul>
              )}
            </div>
          </>
        )}
      </section>

      {/* Transfer (Move / Copy) Anchored Popover */}
      {transferMenu &&
        selectedPlaylist &&
        typeof document !== "undefined" &&
        createPortal(
          <div
            ref={transferPopoverRef}
            role="dialog"
            aria-label="Déplacer ou copier vers une playlist"
            style={{
              top: transferPopoverTop,
              left: transferPopoverLeft,
              width: "264px",
            }}
            className={`modal-surface fixed z-[60] rounded-[16px] p-1.5 ${
              transferOpenUp ? "origin-bottom-right" : "origin-top-right"
            }`}
          >
            <div className="px-2.5 pb-1 pt-1 text-[10.5px] font-semibold uppercase tracking-[0.1em] text-muted">
              Déplacer / copier vers
            </div>

            {otherPlaylists.length > 0 ? (
              <ul className="custom-scrollbar max-h-[180px] space-y-0.5 overflow-y-auto px-0.5">
                {otherPlaylists.map((target) => (
                  <li
                    key={target.id}
                    className="flex items-center justify-between gap-1 rounded-[10px] px-2 py-1.5 hover:bg-[var(--content-card-hover)]"
                  >
                    <button
                      type="button"
                      onClick={() => {
                        void onTransferTrack(
                          selectedPlaylist.id,
                          target.id,
                          transferMenu.trackId,
                          false,
                        );
                        setTransferMenu(null);
                      }}
                      className="flex min-w-0 flex-1 cursor-pointer items-center gap-2 text-left text-[12px] font-medium text-primary"
                      title={`Déplacer vers ${target.name}`}
                    >
                      <ListMusic className="h-3.5 w-3.5 shrink-0 text-sky-400" />
                      <span className="truncate">{target.name}</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        void onTransferTrack(
                          selectedPlaylist.id,
                          target.id,
                          transferMenu.trackId,
                          true,
                        );
                        setTransferMenu(null);
                      }}
                      title={`Copier vers ${target.name}`}
                      aria-label={`Copier vers ${target.name}`}
                      className="flex h-6 w-6 shrink-0 cursor-pointer items-center justify-center rounded-[6px] text-muted transition-colors hover:bg-white/10 hover:text-primary"
                    >
                      <Copy className="h-3 w-3" />
                    </button>
                  </li>
                ))}
              </ul>
            ) : (
              <p className="px-2.5 py-2 text-[11.5px] text-muted">
                Créez une autre playlist ci-dessous pour déplacer cette piste.
              </p>
            )}

            <form
              onSubmit={(e) => {
                e.preventDefault();
                const cleaned = transferNewName.trim();
                if (!cleaned) return;
                void onCreateAndTransferTrack(
                  selectedPlaylist.id,
                  transferMenu.trackId,
                  cleaned,
                  false,
                );
                setTransferNewName("");
                setTransferMenu(null);
              }}
              className="mt-1.5 flex items-center gap-1.5 border-t border-[var(--content-divider)] px-0.5 pt-1.5"
            >
              <input
                type="text"
                value={transferNewName}
                onChange={(e) => setTransferNewName(e.target.value)}
                placeholder="Nouvelle playlist…"
                className="min-w-0 flex-1 rounded-[10px] border border-[var(--content-border)] bg-[var(--content-card-bg)] px-2.5 py-1.5 text-[12px] text-primary placeholder:text-muted focus:border-sky-400/60 focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/40"
              />
              <button
                type="submit"
                disabled={transferNewName.trim().length === 0}
                className="liquid-glass-primary inline-flex shrink-0 cursor-pointer items-center gap-1 whitespace-nowrap rounded-[10px] px-2.5 py-1.5 text-[11.5px] font-semibold disabled:cursor-not-allowed disabled:opacity-45"
              >
                <Plus className="h-3 w-3" />
                <span>Déplacer</span>
              </button>
            </form>
          </div>,
          document.body,
        )}

      <AiPlaylistGeneratorModal
        open={aiModalOpen}
        onClose={() => setAiModalOpen(false)}
        libraryTracks={libraryTracks}
        proDjMode={proDjMode}
        keyFormat={keyFormat}
        onCreateFromProposal={onCreateAiPlaylist}
        onOpenSettings={onOpenSettings}
        onGoToLibrary={onGoToLibrary}
      />
    </div>
  );
}
