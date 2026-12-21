import { useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  ArrowLeft,
  ArrowRightLeft,
  Camera,
  Check,
  ChevronDown,
  Copy,
  Download,
  FolderOpen,
  GripVertical,
  ImagePlus,
  Info,
  ListMusic,
  Music,
  Pencil,
  Plus,
  RotateCcw,
  Search,
  Sparkles,
  Trash2,
  X,
} from "lucide-react";
import { useI18n } from "../../hooks/useI18n";
import {
  isTauriEnvironment,
  openArtworkFileDialog,
  toLocalAssetUrl,
} from "../../services/tauriBridge";
import type {
  AudioTrackItem,
  KeyFormat,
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
  onUpdatePlaylistDetails: (
    id: string,
    name: string,
    description: string | null,
  ) => Promise<Playlist | null>;
  onSetPlaylistCover: (
    id: string,
    sourceImagePath: string,
  ) => Promise<Playlist | null>;
  onClearPlaylistCover: (id: string) => Promise<Playlist | null>;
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

function resolvePlaylistCustomCover(playlist: Playlist): string | undefined {
  if (!playlist.coverPath) return undefined;
  const base = toLocalAssetUrl(playlist.coverPath);
  const sep = base.includes("?") ? "&" : "?";
  return `${base}${sep}v=${playlist.updatedAt}`;
}

function resolvePlaylistDisplayCover(
  playlist: Playlist,
  libraryByPath: ReadonlyMap<string, AudioTrackItem>,
  brokenArtworkUrls: ReadonlySet<string>,
): string | undefined {
  const custom = resolvePlaylistCustomCover(playlist);
  if (custom && !brokenArtworkUrls.has(custom)) return custom;
  for (const track of playlist.tracks) {
    const src = resolvePlaylistTrackArtwork(track, libraryByPath);
    if (src && !brokenArtworkUrls.has(src)) return src;
  }
  return undefined;
}

function moveItemToEdge<T>(
  list: T[],
  fromIndex: number,
  targetIndex: number,
  position: "before" | "after",
): T[] {
  if (fromIndex === -1 || targetIndex === -1) return list;
  const next = list.slice();
  const [moved] = next.splice(fromIndex, 1);
  if (moved === undefined) return list;
  let insertIndex = position === "before" ? targetIndex : targetIndex + 1;
  if (fromIndex < insertIndex) {
    insertIndex -= 1;
  }
  const bounded = Math.max(0, Math.min(next.length, insertIndex));
  next.splice(bounded, 0, moved);
  return next;
}

interface DropEdgeTarget {
  id: string;
  position: "before" | "after";
}

type DragGhostPayload =
  | {
      kind: "playlist";
      playlist: Playlist;
      artworkSrc?: string;
    }
  | {
      kind: "track";
      track: PlaylistTrackRef;
      artworkSrc?: string;
    };

function InsertionIndicator({ position }: { position: "before" | "after" }) {
  return (
    <div
      aria-hidden="true"
      className={`pointer-events-none absolute inset-x-1.5 z-20 flex items-center ${
        position === "before" ? "-top-[3px]" : "-bottom-[3px]"
      }`}
    >
      <span className="h-2 w-2 shrink-0 rounded-full bg-sky-400 shadow-[0_0_8px_rgba(56,189,248,0.85)] ring-2 ring-sky-400/30" />
      <span className="h-[2px] flex-1 rounded-full bg-sky-400 shadow-[0_0_8px_rgba(56,189,248,0.65)]" />
    </div>
  );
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
  onUpdatePlaylistDetails,
  onSetPlaylistCover,
  onClearPlaylistCover,
  onDeletePlaylist,
  onReorderPlaylists,
  onRemoveTrack,
  onReorderTracks,
  onTransferTrack,
  onCreateAndTransferTrack,
  onExportM3u8,
  onCreateAiPlaylist,
  libraryTracks,
  isExporting,
  proDjMode,
  keyFormat,
  onGoToLibrary,
  onOpenSettings,
}: PlaylistsViewProps) {
  const { t, tp } = useI18n();
  const formatTrackCount = (count: number) =>
    tp("common.trackCount.one", "common.trackCount.other", count);
  const [isCreating, setIsCreating] = useState(false);
  const [aiModalOpen, setAiModalOpen] = useState(false);
  const [newPlaylistName, setNewPlaylistName] = useState("");
  const [editingPlaylistId, setEditingPlaylistId] = useState<string | null>(
    null,
  );
  const [editingName, setEditingName] = useState("");
  const [editModalPlaylistId, setEditModalPlaylistId] = useState<string | null>(
    null,
  );
  const [editModalName, setEditModalName] = useState("");
  const [editModalDescription, setEditModalDescription] = useState("");
  const [isSavingDetails, setIsSavingDetails] = useState(false);
  const [isUpdatingCover, setIsUpdatingCover] = useState(false);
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

  // Pointer-Events drag state with floating ghost card & blue insertion line
  const [draggingPlaylistId, setDraggingPlaylistId] = useState<string | null>(
    null,
  );
  const [playlistDropTarget, setPlaylistDropTarget] =
    useState<DropEdgeTarget | null>(null);
  const [draggingTrackId, setDraggingTrackId] = useState<string | null>(null);
  const [trackDropTarget, setTrackDropTarget] =
    useState<DropEdgeTarget | null>(null);
  const [trackDropOntoPlaylistId, setTrackDropOntoPlaylistId] = useState<
    string | null
  >(null);
  const [dragGhost, setDragGhost] = useState<DragGhostPayload | null>(null);

  const exportMenuRef = useRef<HTMLDivElement | null>(null);
  const transferPopoverRef = useRef<HTMLDivElement | null>(null);
  const newPlaylistInputRef = useRef<HTMLInputElement | null>(null);
  const renameInputRef = useRef<HTMLInputElement | null>(null);
  const editModalNameInputRef = useRef<HTMLInputElement | null>(null);
  const activeDragCleanupRef = useRef<(() => void) | null>(null);
  const ghostElRef = useRef<HTMLDivElement | null>(null);
  const ghostPosRef = useRef<{ x: number; y: number }>({ x: 0, y: 0 });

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
    return resolvePlaylistDisplayCover(
      selectedPlaylist,
      libraryByPath,
      brokenArtworkUrls,
    );
  }, [selectedPlaylist, libraryByPath, brokenArtworkUrls]);

  const editModalPlaylist = useMemo(
    () =>
      editModalPlaylistId
        ? (playlists.find((p) => p.id === editModalPlaylistId) ?? null)
        : null,
    [playlists, editModalPlaylistId],
  );

  const editModalCoverArtwork = useMemo(() => {
    if (!editModalPlaylist) return undefined;
    return resolvePlaylistDisplayCover(
      editModalPlaylist,
      libraryByPath,
      brokenArtworkUrls,
    );
  }, [editModalPlaylist, libraryByPath, brokenArtworkUrls]);

  useEffect(() => {
    if (!editModalPlaylistId) return;
    const timer = window.setTimeout(() => {
      editModalNameInputRef.current?.focus();
      editModalNameInputRef.current?.select();
    }, 30);
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !isSavingDetails && !isUpdatingCover) {
        setEditModalPlaylistId(null);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [editModalPlaylistId, isSavingDetails, isUpdatingCover]);

  const openEditModal = (playlist: Playlist) => {
    setConfirmDeleteId(null);
    setEditingPlaylistId(null);
    setEditModalPlaylistId(playlist.id);
    setEditModalName(playlist.name);
    setEditModalDescription(playlist.description ?? "");
  };

  const handleSavePlaylistDetails = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!editModalPlaylist || isSavingDetails) return;
    const cleaned = editModalName.trim();
    if (!cleaned) return;
    setIsSavingDetails(true);
    try {
      const updated = await onUpdatePlaylistDetails(
        editModalPlaylist.id,
        cleaned,
        editModalDescription.trim() || null,
      );
      if (updated) {
        setEditModalPlaylistId(null);
      }
    } finally {
      setIsSavingDetails(false);
    }
  };

  const handlePickPlaylistCover = async (playlistId: string) => {
    if (!isTauriEnvironment() || isUpdatingCover) return;
    try {
      const picked = await openArtworkFileDialog();
      if (!picked) return;
      setIsUpdatingCover(true);
      await onSetPlaylistCover(playlistId, picked);
    } finally {
      setIsUpdatingCover(false);
    }
  };

  const handleClearPlaylistCover = async (playlistId: string) => {
    if (isUpdatingCover) return;
    setIsUpdatingCover(true);
    try {
      await onClearPlaylistCover(playlistId);
    } finally {
      setIsUpdatingCover(false);
    }
  };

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

  const updateGhostTransform = (x: number, y: number) => {
    ghostPosRef.current = { x, y };
    if (ghostElRef.current) {
      ghostElRef.current.style.transform = `translate3d(${Math.round(x + 14)}px, ${Math.round(y + 14)}px, 0) scale(1.02)`;
    }
  };

  // Pointer-Events drag for reordering playlists (ghost card + blue insertion bar)
  const handlePlaylistDragStart = (
    event: React.PointerEvent<HTMLButtonElement>,
    sourcePlaylist: Playlist,
  ) => {
    if (event.button !== 0 || playlists.length < 2) return;
    event.stopPropagation();
    activeDragCleanupRef.current?.();
    const sourceId = sourcePlaylist.id;
    const startX = event.clientX;
    const startY = event.clientY;
    let active = false;
    let latestTarget: DropEdgeTarget | null = null;

    const cleanup = () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onCancel);
      window.removeEventListener("blur", onCancel);
      window.removeEventListener("keydown", onKeyDown);
      setDraggingPlaylistId(null);
      setPlaylistDropTarget(null);
      setDragGhost(null);
      if (activeDragCleanupRef.current === cleanup) {
        activeDragCleanupRef.current = null;
      }
    };

    const onKeyDown = (keyEvent: KeyboardEvent) => {
      if (keyEvent.key === "Escape") {
        cleanup();
      }
    };

    const onMove = (moveEvent: PointerEvent) => {
      const dist = Math.hypot(
        moveEvent.clientX - startX,
        moveEvent.clientY - startY,
      );
      if (!active && dist < 5) return;
      if (!active) {
        active = true;
        ghostPosRef.current = { x: moveEvent.clientX, y: moveEvent.clientY };
        setDraggingPlaylistId(sourceId);
        setDragGhost({
          kind: "playlist",
          playlist: sourcePlaylist,
          artworkSrc: resolvePlaylistDisplayCover(
            sourcePlaylist,
            libraryByPath,
            brokenArtworkUrls,
          ),
        });
      }
      updateGhostTransform(moveEvent.clientX, moveEvent.clientY);

      const el = document.elementFromPoint(
        moveEvent.clientX,
        moveEvent.clientY,
      );
      const item = el?.closest<HTMLElement>("[data-playlist-item-id]");
      const targetId = item?.dataset.playlistItemId ?? null;
      if (item && targetId && targetId !== sourceId) {
        const rect = item.getBoundingClientRect();
        const position: "before" | "after" =
          moveEvent.clientY < rect.top + rect.height / 2 ? "before" : "after";
        latestTarget = { id: targetId, position };
      } else {
        latestTarget = null;
      }
      setPlaylistDropTarget(latestTarget);
    };

    const onCancel = () => {
      cleanup();
    };

    const onUp = () => {
      const drop = latestTarget;
      cleanup();

      if (active && drop && drop.id !== sourceId) {
        const fromIdx = playlists.findIndex((p) => p.id === sourceId);
        const toIdx = playlists.findIndex((p) => p.id === drop.id);
        if (fromIdx !== -1 && toIdx !== -1) {
          const reordered = moveItemToEdge(
            playlists,
            fromIdx,
            toIdx,
            drop.position,
          ).map((p) => p.id);
          void onReorderPlaylists(reordered);
        }
      }
    };

    activeDragCleanupRef.current = cleanup;
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onCancel);
    window.addEventListener("blur", onCancel);
    window.addEventListener("keydown", onKeyDown);
  };

  // Pointer-Events drag for reordering tracks OR moving a track onto a playlist (ghost card + blue insertion bar)
  const handleTrackDragStart = (
    event: React.PointerEvent<HTMLButtonElement>,
    sourceTrack: PlaylistTrackRef,
  ) => {
    if (event.button !== 0 || !selectedPlaylist) return;
    event.stopPropagation();
    activeDragCleanupRef.current?.();
    const sourceTrackId = sourceTrack.id;
    const startX = event.clientX;
    const startY = event.clientY;
    let active = false;
    let latestTrackTarget: DropEdgeTarget | null = null;
    let latestPlaylistTarget: string | null = null;

    const cleanup = () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onCancel);
      window.removeEventListener("blur", onCancel);
      window.removeEventListener("keydown", onKeyDown);
      setDraggingTrackId(null);
      setTrackDropTarget(null);
      setTrackDropOntoPlaylistId(null);
      setDragGhost(null);
      if (activeDragCleanupRef.current === cleanup) {
        activeDragCleanupRef.current = null;
      }
    };

    const onKeyDown = (keyEvent: KeyboardEvent) => {
      if (keyEvent.key === "Escape") {
        cleanup();
      }
    };

    const onMove = (moveEvent: PointerEvent) => {
      const dist = Math.hypot(
        moveEvent.clientX - startX,
        moveEvent.clientY - startY,
      );
      if (!active && dist < 5) return;
      if (!active) {
        active = true;
        ghostPosRef.current = { x: moveEvent.clientX, y: moveEvent.clientY };
        setDraggingTrackId(sourceTrackId);
        const art = resolvePlaylistTrackArtwork(sourceTrack, libraryByPath);
        setDragGhost({
          kind: "track",
          track: sourceTrack,
          artworkSrc: art && !brokenArtworkUrls.has(art) ? art : undefined,
        });
      }
      updateGhostTransform(moveEvent.clientX, moveEvent.clientY);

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
        setTrackDropTarget(null);
        return;
      }

      latestPlaylistTarget = null;
      setTrackDropOntoPlaylistId(null);

      if (canReorderTracks) {
        const trackRow = el?.closest<HTMLElement>("[data-track-row-id]");
        const targetTrackId = trackRow?.dataset.trackRowId ?? null;
        if (trackRow && targetTrackId && targetTrackId !== sourceTrackId) {
          const rect = trackRow.getBoundingClientRect();
          const position: "before" | "after" =
            moveEvent.clientY < rect.top + rect.height / 2 ? "before" : "after";
          latestTrackTarget = { id: targetTrackId, position };
        } else {
          latestTrackTarget = null;
        }
        setTrackDropTarget(latestTrackTarget);
      }
    };

    const onCancel = () => {
      cleanup();
    };

    const onUp = () => {
      const targetPl = latestPlaylistTarget;
      const targetTr = latestTrackTarget;
      cleanup();

      if (!active) return;

      if (targetPl && targetPl !== selectedPlaylist.id) {
        void onTransferTrack(
          selectedPlaylist.id,
          targetPl,
          sourceTrackId,
          false,
        );
        return;
      }

      if (canReorderTracks && targetTr && targetTr.id !== sourceTrackId) {
        const fromIdx = selectedPlaylist.tracks.findIndex(
          (t) => t.id === sourceTrackId,
        );
        const toIdx = selectedPlaylist.tracks.findIndex(
          (t) => t.id === targetTr.id,
        );
        if (fromIdx !== -1 && toIdx !== -1) {
          const reorderedIds = moveItemToEdge(
            selectedPlaylist.tracks,
            fromIdx,
            toIdx,
            targetTr.position,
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
    window.addEventListener("keydown", onKeyDown);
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
              {t("playlists.myPlaylists")}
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
            <span>{t("playlists.newShort")}</span>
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
              placeholder={t("playlists.namePlaceholder")}
              aria-label={t("playlists.newAria")}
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
                {t("common.cancel")}
              </button>
              <button
                type="submit"
                disabled={newPlaylistName.trim().length === 0}
                className="liquid-glass-primary inline-flex cursor-pointer items-center gap-1 whitespace-nowrap rounded-[8px] px-2.5 py-1 text-[11.5px] font-semibold disabled:cursor-not-allowed disabled:opacity-45"
              >
                <Check className="h-3 w-3" strokeWidth={2.2} />
                <span>{t("common.create")}</span>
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
                {t("playlists.emptyTitle")}
              </p>
              <p className="mt-1 max-w-[200px] text-[11.5px] leading-relaxed text-muted">
                {t("playlists.emptySubtitleBefore")}
                <span className="font-mono text-secondary">.m3u8</span>
                {t("playlists.emptySubtitleAfter")}
              </p>
            </div>
          ) : (
            <ul className="space-y-1">
              {playlists.map((playlist) => {
                const isSelected = selectedPlaylist?.id === playlist.id;
                const isEditing = editingPlaylistId === playlist.id;
                const isConfirmingDelete = confirmDeleteId === playlist.id;
                const isBeingDragged = draggingPlaylistId === playlist.id;
                const dropEdge =
                  playlistDropTarget?.id === playlist.id
                    ? playlistDropTarget.position
                    : null;
                const isTrackDropTarget =
                  trackDropOntoPlaylistId === playlist.id;
                const playlistThumb = resolvePlaylistDisplayCover(
                  playlist,
                  libraryByPath,
                  brokenArtworkUrls,
                );

                return (
                  <li
                    key={playlist.id}
                    data-playlist-item-id={playlist.id}
                    data-playlist-drop-id={playlist.id}
                    className={`group relative rounded-[14px] border transition-all duration-150 ${
                      isTrackDropTarget
                        ? "border-sky-400/75 bg-sky-500/18 shadow-[0_0_0_1px_rgba(56,189,248,0.28)]"
                        : isSelected
                          ? "liquid-glass-active"
                          : "border-transparent hover:bg-[var(--content-card-hover)]"
                    } ${isBeingDragged ? "opacity-40" : ""}`}
                  >
                    {dropEdge && <InsertionIndicator position={dropEdge} />}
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
                          aria-label={t("playlists.renameAria")}
                          className="min-w-0 flex-1 rounded-[8px] border border-[var(--content-border)] bg-[var(--content-bg)] px-2 py-1 text-[12.5px] font-medium text-primary focus:border-sky-400/60 focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/40"
                        />
                      </form>
                    ) : isConfirmingDelete ? (
                      <div className="flex flex-col gap-2 p-2.5">
                        <p className="text-[11.5px] font-medium text-primary">
                          {t("playlists.confirmDelete", { name: playlist.name })}
                        </p>
                        <div className="flex items-center justify-end gap-1.5">
                          <button
                            type="button"
                            onClick={() => setConfirmDeleteId(null)}
                            className="cursor-pointer whitespace-nowrap rounded-[8px] px-2.5 py-1 text-[11px] font-medium text-secondary hover:bg-[var(--content-card-hover)] hover:text-primary"
                          >
                            {t("common.cancel")}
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
                            <span>{t("common.delete")}</span>
                          </button>
                        </div>
                      </div>
                    ) : (
                      <div className="flex items-center gap-2 px-2 py-2">
                        <button
                          type="button"
                          onPointerDown={(e) =>
                            handlePlaylistDragStart(e, playlist)
                          }
                          title={t("playlists.dragToReorderTitle")}
                          aria-label={t("playlists.reorderAria", {
                            name: playlist.name,
                          })}
                          className="flex h-6 w-4 shrink-0 cursor-grab items-center justify-center rounded-[6px] text-muted opacity-45 transition-opacity hover:opacity-100 active:cursor-grabbing"
                        >
                          <GripVertical className="h-3.5 w-3.5" />
                        </button>

                        <button
                          type="button"
                          onClick={() => onSelectPlaylist(playlist.id)}
                          className="flex min-w-0 flex-1 cursor-pointer items-center gap-2.5 rounded-[8px] text-left"
                        >
                          <div className="flex h-8 w-8 shrink-0 items-center justify-center overflow-hidden rounded-[8px] border border-[var(--content-border)] bg-[var(--content-card-bg)]">
                            {playlistThumb ? (
                              <img
                                src={playlistThumb}
                                alt=""
                                onError={() => handleArtworkError(playlistThumb)}
                                className="h-full w-full object-cover"
                              />
                            ) : (
                              <ListMusic
                                className="h-3.5 w-3.5 text-sky-400"
                                strokeWidth={1.9}
                              />
                            )}
                          </div>
                          <div className="flex min-w-0 flex-1 flex-col">
                            <span className="w-full truncate text-[13px] font-medium text-primary">
                              {playlist.name}
                            </span>
                            <span className="numeric-tabular text-[11px] text-muted">
                              {formatTrackCount(playlist.tracks.length)}
                              {isTrackDropTarget
                                ? t("playlists.dropHereSuffix")
                                : ""}
                            </span>
                          </div>
                        </button>

                        <div className="flex shrink-0 items-center gap-0.5 opacity-0 transition-opacity group-hover:opacity-100 group-focus-within:opacity-100">
                          <button
                            type="button"
                            onClick={() => openEditModal(playlist)}
                            title={t("playlists.editDetailsTitle")}
                            aria-label={t("playlists.editPlaylistAria", {
                              name: playlist.name,
                            })}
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
                            title={t("common.delete")}
                            aria-label={t("playlists.deletePlaylistAria", {
                              name: playlist.name,
                            })}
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
            {t("playlists.dragTip")}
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
              {t("playlists.firstTitle")}
            </h3>
            <p className="mt-1.5 max-w-[44ch] text-[13px] leading-relaxed text-secondary">
              {t("playlists.firstSubtitleBefore")}
              <span className="font-mono text-primary">.m3u8</span>
              {t("playlists.firstSubtitleAfter")}
            </p>
            <div className="mt-5 flex flex-wrap items-center justify-center gap-2.5">
              <button
                type="button"
                onClick={() => setIsCreating(true)}
                className="liquid-glass-primary inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-5 py-2.5 text-[13px] font-semibold transition-transform active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50"
              >
                <Plus className="h-4 w-4" strokeWidth={2.2} />
                <span>{t("playlists.newButton")}</span>
              </button>
              <button
                type="button"
                onClick={() => setAiModalOpen(true)}
                className="liquid-glass-pill inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-4 py-2.5 text-[13px] font-medium text-primary transition-transform active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50"
              >
                <Sparkles className="h-4 w-4 text-sky-400" strokeWidth={2} />
                <span>{t("playlists.generateAi")}</span>
              </button>
            </div>
          </div>
        ) : (
          <>
            {/* Playlist Header */}
            <div className="flex flex-wrap items-center justify-between gap-4 border-b border-[var(--content-divider)] px-5 py-4">
              <div className="flex min-w-0 items-center gap-3.5">
                <button
                  type="button"
                  disabled={isUpdatingCover}
                  onClick={() => {
                    if (isTauriEnvironment()) {
                      void handlePickPlaylistCover(selectedPlaylist.id);
                    } else {
                      openEditModal(selectedPlaylist);
                    }
                  }}
                  title={t("playlists.changeCoverTitle")}
                  aria-label={t("playlists.changeCoverAria")}
                  className="group/cover relative flex h-16 w-16 shrink-0 cursor-pointer items-center justify-center overflow-hidden rounded-[12px] border border-[var(--content-border)] bg-[var(--content-card-bg)] shadow-sm transition-transform active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50 disabled:cursor-wait"
                >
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
                  <span className="absolute inset-0 flex items-center justify-center bg-black/50 text-white opacity-0 transition-opacity duration-150 group-hover/cover:opacity-100 group-focus-visible/cover:opacity-100">
                    <Camera className="h-5 w-5" strokeWidth={1.9} />
                  </span>
                </button>

                <div className="min-w-0">
                  <div className="flex items-center gap-2">
                    <h3 className="truncate text-[19px] font-semibold tracking-[-0.02em] text-primary">
                      {selectedPlaylist.name}
                    </h3>
                    <button
                      type="button"
                      onClick={() => openEditModal(selectedPlaylist)}
                      title={t("playlists.editSelectedTitle")}
                      aria-label={t("playlists.editSelectedAria")}
                      className="liquid-glass-pill inline-flex shrink-0 cursor-pointer items-center gap-1 whitespace-nowrap rounded-full px-2.5 py-0.5 text-[11px] font-medium text-secondary transition-all hover:text-primary active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50"
                    >
                      <Pencil className="h-3 w-3" />
                      <span>{t("common.modify")}</span>
                    </button>
                  </div>
                  {selectedPlaylist.description && (
                    <p className="mt-0.5 line-clamp-1 max-w-[54ch] text-[12px] text-secondary">
                      {selectedPlaylist.description}
                    </p>
                  )}
                  <p className="numeric-tabular mt-0.5 text-[11.5px] text-muted">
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
                    placeholder={t("playlists.filterPlaceholder")}
                    className="w-full bg-transparent text-[12px] text-primary placeholder:text-muted focus:outline-none"
                  />
                  {searchQuery && (
                    <button
                      type="button"
                      onClick={() => setSearchQuery("")}
                      aria-label={t("playlists.clearFilterAria")}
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
                  <span>{t("playlists.generateAi")}</span>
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
                    <span>{t("playlists.exportM3u8")}</span>
                    <ChevronDown
                      className={`h-3.5 w-3.5 transition-transform duration-150 ${
                        exportMenuOpen ? "rotate-180" : ""
                      }`}
                    />
                  </button>

                  {exportMenuOpen && (
                    <div
                      role="menu"
                      aria-label={t("playlists.exportMenuAria")}
                      className="modal-surface-solid animate-hig-popover origin-top-right absolute right-0 top-full z-40 mt-1.5 w-[268px] rounded-[16px] p-1.5"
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
                          {t("playlists.exportItunes")}
                        </span>
                        <span className="text-[11px] text-muted">
                          {t("playlists.exportItunesSub")}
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
                          {t("playlists.exportPsp")}
                        </span>
                        <span className="text-[11px] text-muted">
                          {t("playlists.exportPspSub")}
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
                          {t("playlists.exportChooseItunes")}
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
                          {t("playlists.exportChoosePsp")}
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
                              {t("playlists.exportAll", {
                                count: playlists.length,
                              })}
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
              <span>{t("playlists.col.titleArtist")}</span>
              <span>{t("playlists.col.album")}</span>
              {proDjMode && (
                <span className="text-right">{t("playlists.col.bpm")}</span>
              )}
              {proDjMode && (
                <span className="text-center">{t("playlists.col.key")}</span>
              )}
              <span className="text-right">{t("playlists.col.duration")}</span>
              <span className="text-right">{t("playlists.col.actions")}</span>
            </div>

            {/* Track Rows */}
            <div className="custom-scrollbar min-h-0 flex-1 overflow-y-auto px-2.5 py-2">
              {selectedPlaylist.tracks.length === 0 ? (
                <div className="flex h-full flex-col items-center justify-center px-6 py-12 text-center">
                  <div className="mb-3 flex h-12 w-12 items-center justify-center rounded-[14px] border border-[var(--content-border)] bg-[var(--content-card-bg)]">
                    <Music className="h-5 w-5 text-sky-400" strokeWidth={1.85} />
                  </div>
                  <p className="text-[14px] font-medium text-primary">
                    {t("playlists.emptyPlaylistTitle")}
                  </p>
                  <p className="mt-1 max-w-[40ch] text-[12px] text-muted">
                    {t("playlists.emptyPlaylistSubtitle")}
                  </p>
                  <button
                    type="button"
                    onClick={onGoToLibrary}
                    className="liquid-glass-pill mt-4 inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-4 py-2 text-[12px] font-medium text-primary"
                  >
                    <ArrowLeft className="h-3.5 w-3.5 text-sky-400" />
                    <span>{t("common.goToLibrary")}</span>
                  </button>
                </div>
              ) : filteredTracks.length === 0 ? (
                <div className="flex h-40 items-center justify-center text-[13px] text-muted">
                  {t("playlists.noFilterMatch", { query: searchQuery })}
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
                    const dropEdge =
                      trackDropTarget?.id === track.id
                        ? trackDropTarget.position
                        : null;

                    return (
                      <li
                        key={track.id}
                        data-track-row-id={track.id}
                        className={`group relative grid items-center gap-3 rounded-[12px] border border-transparent px-2.5 py-2 transition-colors duration-150 hover:bg-[var(--content-card-hover)] ${
                          proDjMode
                            ? "grid-cols-[44px_minmax(0,1fr)_110px_60px_62px_62px_72px]"
                            : "grid-cols-[44px_minmax(0,1fr)_120px_64px_72px]"
                        } ${isDragged ? "opacity-40" : ""}`}
                      >
                        {dropEdge && <InsertionIndicator position={dropEdge} />}
                        <div className="flex items-center justify-center gap-0.5">
                          <button
                            type="button"
                            onPointerDown={(e) => handleTrackDragStart(e, track)}
                            title={
                              canReorderTracks
                                ? t("playlists.dragTrackReorderTitle")
                                : t("playlists.dragTrackLeftTitle")
                            }
                            aria-label={t("playlists.moveTrackAria", {
                              title: track.title,
                            })}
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
                            title={t("playlists.transferTitle")}
                            aria-label={t("playlists.transferAria", {
                              title: track.title,
                            })}
                            className="flex h-7 w-7 cursor-pointer items-center justify-center rounded-full border border-[var(--content-border)] bg-[var(--content-card-bg)] text-secondary transition-colors hover:bg-[var(--content-card-hover)] hover:text-primary"
                          >
                            <ArrowRightLeft className="h-3.5 w-3.5" />
                          </button>

                          <button
                            type="button"
                            onClick={() =>
                              void onRemoveTrack(selectedPlaylist.id, track.id)
                            }
                            title={t("playlists.removeTrackTitle")}
                            aria-label={t("playlists.removeTrackAria", {
                              title: track.title,
                            })}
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
            aria-label={t("playlists.transferPopoverAria")}
            style={{
              top: transferPopoverTop,
              left: transferPopoverLeft,
              width: "264px",
            }}
            className={`modal-surface-solid animate-hig-popover fixed z-[60] rounded-[16px] p-1.5 ${
              transferOpenUp ? "origin-bottom-right" : "origin-top-right"
            }`}
          >
            <div className="px-2.5 pb-1 pt-1 text-[10.5px] font-semibold uppercase tracking-[0.1em] text-muted">
              {t("playlists.transferPopoverHeader")}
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
                      title={t("playlists.moveToTitle", { name: target.name })}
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
                      title={t("playlists.copyToTitle", { name: target.name })}
                      aria-label={t("playlists.copyToAria", {
                        name: target.name,
                      })}
                      className="flex h-6 w-6 shrink-0 cursor-pointer items-center justify-center rounded-[6px] text-muted transition-colors hover:bg-white/10 hover:text-primary"
                    >
                      <Copy className="h-3 w-3" />
                    </button>
                  </li>
                ))}
              </ul>
            ) : (
              <p className="px-2.5 py-2 text-[11.5px] text-muted">
                {t("playlists.transferEmpty")}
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
                placeholder={t("playlistPopover.newPlaceholder")}
                className="min-w-0 flex-1 rounded-[10px] border border-[var(--content-border)] bg-[var(--content-card-bg)] px-2.5 py-1.5 text-[12px] text-primary placeholder:text-muted focus:border-sky-400/60 focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/40"
              />
              <button
                type="submit"
                disabled={transferNewName.trim().length === 0}
                className="liquid-glass-primary inline-flex shrink-0 cursor-pointer items-center gap-1 whitespace-nowrap rounded-[10px] px-2.5 py-1.5 text-[11.5px] font-semibold disabled:cursor-not-allowed disabled:opacity-45"
              >
                <Plus className="h-3 w-3" />
                <span>{t("playlists.move")}</span>
              </button>
            </form>
          </div>,
          document.body,
        )}

      {/* Edit Playlist Details & Cover Modal */}
      {editModalPlaylist &&
        typeof document !== "undefined" &&
        createPortal(
          <div
            role="dialog"
            aria-modal="true"
            aria-labelledby="edit-playlist-modal-title"
            onMouseDown={(event) => {
              if (
                event.target === event.currentTarget &&
                !isSavingDetails &&
                !isUpdatingCover
              ) {
                setEditModalPlaylistId(null);
              }
            }}
            className="fixed inset-0 z-50 flex items-center justify-center bg-black/55 p-4 backdrop-blur-md"
          >
            <form
              onSubmit={(e) => void handleSavePlaylistDetails(e)}
              className="modal-surface-solid animate-hig-modal relative flex w-full max-w-lg flex-col gap-4 rounded-[24px] p-5 sm:p-6"
            >
              <div className="flex items-center justify-between gap-3">
                <h2
                  id="edit-playlist-modal-title"
                  className="text-[16.5px] font-semibold tracking-[-0.02em] text-primary"
                >
                  {t("playlists.editModalTitle")}
                </h2>
                <button
                  type="button"
                  disabled={isSavingDetails || isUpdatingCover}
                  onClick={() => setEditModalPlaylistId(null)}
                  aria-label={t("common.close")}
                  className="flex h-8 w-8 cursor-pointer items-center justify-center rounded-full text-secondary transition-colors hover:bg-[var(--content-card-hover)] hover:text-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50"
                >
                  <X className="h-4 w-4" />
                </button>
              </div>

              {/* Cover Picker Row */}
              <div className="modal-subcard-solid flex items-center gap-3.5 rounded-[16px] p-3">
                <div className="modal-field-solid flex h-16 w-16 shrink-0 items-center justify-center overflow-hidden rounded-[12px]">
                  {editModalCoverArtwork ? (
                    <img
                      src={editModalCoverArtwork}
                      alt={editModalPlaylist.name}
                      onError={() => handleArtworkError(editModalCoverArtwork)}
                      className="h-full w-full object-cover"
                    />
                  ) : (
                    <ListMusic
                      className="h-7 w-7 text-sky-400"
                      strokeWidth={1.8}
                    />
                  )}
                </div>
                <div className="flex min-w-0 flex-1 flex-col gap-1.5">
                  <span className="text-[12px] font-semibold text-primary">
                    {t("playlists.coverLabel")}
                  </span>
                  <div className="flex flex-wrap items-center gap-1.5">
                    <button
                      type="button"
                      disabled={isUpdatingCover || !isTauriEnvironment()}
                      onClick={() =>
                        void handlePickPlaylistCover(editModalPlaylist.id)
                      }
                      className="liquid-glass-pill inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3 py-1 text-[11.5px] font-medium text-primary transition-transform active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50 disabled:cursor-not-allowed disabled:opacity-50"
                    >
                      <ImagePlus className="h-3.5 w-3.5 text-sky-400" />
                      <span>
                        {isUpdatingCover
                          ? t("common.saving")
                          : t("playlists.pickCover")}
                      </span>
                    </button>
                    {editModalPlaylist.coverPath && (
                      <button
                        type="button"
                        disabled={isUpdatingCover}
                        onClick={() =>
                          void handleClearPlaylistCover(editModalPlaylist.id)
                        }
                        className="inline-flex cursor-pointer items-center gap-1 whitespace-nowrap rounded-full border border-[var(--content-border)] px-2.5 py-1 text-[11px] font-medium text-secondary transition-colors hover:bg-[var(--content-card-hover)] hover:text-primary active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50 disabled:opacity-50"
                      >
                        <RotateCcw className="h-3 w-3" />
                        <span>{t("playlists.resetCover")}</span>
                      </button>
                    )}
                  </div>
                </div>
              </div>

              {/* Name Input */}
              <div className="flex flex-col gap-1.5">
                <label
                  htmlFor="edit-playlist-name-input"
                  className="text-[11px] font-semibold uppercase tracking-wider text-muted"
                >
                  {t("playlists.nameLabel")}
                </label>
                <input
                  ref={editModalNameInputRef}
                  id="edit-playlist-name-input"
                  type="text"
                  value={editModalName}
                  onChange={(e) => setEditModalName(e.target.value)}
                  placeholder={t("playlists.namePlaceholder")}
                  className="modal-field-solid w-full rounded-[12px] px-3 py-2 text-[13px] font-medium text-primary placeholder:text-muted focus:border-sky-400/60 focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/40"
                />
              </div>

              {/* Description Textarea */}
              <div className="flex flex-col gap-1.5">
                <label
                  htmlFor="edit-playlist-description-input"
                  className="text-[11px] font-semibold uppercase tracking-wider text-muted"
                >
                  {t("playlists.descriptionLabel")}
                </label>
                <textarea
                  id="edit-playlist-description-input"
                  rows={2}
                  value={editModalDescription}
                  onChange={(e) => setEditModalDescription(e.target.value)}
                  placeholder={t("playlists.descriptionPlaceholder")}
                  className="modal-field-solid w-full resize-none rounded-[12px] px-3 py-2 text-[12.5px] leading-relaxed text-primary placeholder:text-muted focus:border-sky-400/60 focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/40"
                />
              </div>

              {/* Discreet M3U8 note */}
              <p className="flex items-start gap-1.5 text-[11px] leading-relaxed text-muted">
                <Info className="mt-0.5 h-3.5 w-3.5 shrink-0 opacity-75" />
                <span>
                  {t("playlists.m3u8NoteBefore")}
                  <code className="text-secondary">.m3u8</code>
                  {t("playlists.m3u8NoteAfter")}
                </span>
              </p>

              <div className="flex items-center justify-end gap-2 border-t border-[var(--content-divider)] pt-3.5">
                <button
                  type="button"
                  disabled={isSavingDetails || isUpdatingCover}
                  onClick={() => setEditModalPlaylistId(null)}
                  className="liquid-glass-pill cursor-pointer whitespace-nowrap rounded-full px-4 py-2 text-[12px] font-medium text-secondary hover:text-primary active:scale-[0.98] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50 disabled:opacity-50"
                >
                  {t("common.cancel")}
                </button>
                <button
                  type="submit"
                  disabled={
                    isSavingDetails ||
                    isUpdatingCover ||
                    !editModalName.trim()
                  }
                  className="liquid-glass-primary inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-4 py-2 text-[12px] font-semibold transition-transform active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50 disabled:cursor-not-allowed disabled:opacity-45"
                >
                  <Check className="h-3.5 w-3.5" strokeWidth={2.2} />
                  <span>
                    {isSavingDetails ? t("common.saving") : t("common.save")}
                  </span>
                </button>
              </div>
            </form>
          </div>,
          document.body,
        )}

      {/* Floating Apple HIG Drag Ghost Card (GPU translate3d, pointer-events-none) */}
      {dragGhost &&
        typeof document !== "undefined" &&
        createPortal(
          <div
            ref={ghostElRef}
            aria-hidden="true"
            style={{
              transform: `translate3d(${Math.round(ghostPosRef.current.x + 14)}px, ${Math.round(ghostPosRef.current.y + 14)}px, 0) scale(1.02)`,
            }}
            className="modal-surface-solid pointer-events-none fixed left-0 top-0 z-[70] flex w-[248px] items-center gap-2.5 rounded-[14px] border border-sky-400/45 px-3 py-2 shadow-2xl will-change-transform"
          >
            <div className="modal-field-solid flex h-9 w-9 shrink-0 items-center justify-center overflow-hidden rounded-[8px]">
              {dragGhost.artworkSrc ? (
                <img
                  src={dragGhost.artworkSrc}
                  alt=""
                  className="h-full w-full object-cover"
                />
              ) : dragGhost.kind === "playlist" ? (
                <ListMusic className="h-4 w-4 text-sky-400" strokeWidth={1.9} />
              ) : (
                <Music className="h-4 w-4 text-sky-400" strokeWidth={1.9} />
              )}
            </div>
            <div className="min-w-0 flex-1">
              <p className="truncate text-[12.5px] font-semibold text-primary">
                {dragGhost.kind === "playlist"
                  ? dragGhost.playlist.name
                  : dragGhost.track.title}
              </p>
              <p className="numeric-tabular truncate text-[11px] text-secondary">
                {dragGhost.kind === "playlist"
                  ? formatTrackCount(dragGhost.playlist.tracks.length)
                  : dragGhost.track.artist}
              </p>
            </div>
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
