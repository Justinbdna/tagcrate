import { useCallback, useEffect, useRef, useState } from "react";
import {
  addTracksToPlaylist as addTracksToPlaylistApi,
  clearPlaylistCover as clearPlaylistCoverApi,
  createPlaylist as createPlaylistApi,
  deletePlaylist as deletePlaylistApi,
  exportLibraryIndex as exportLibraryIndexApi,
  exportPlaylistM3u8 as exportPlaylistM3u8Api,
  isTauriEnvironment,
  listPlaylists as listPlaylistsApi,
  removeTrackFromPlaylist as removeTrackFromPlaylistApi,
  reorderPlaylists as reorderPlaylistsApi,
  reorderPlaylistTracks as reorderPlaylistTracksApi,
  setPlaylistCover as setPlaylistCoverApi,
  subscribeToPlaylistsUpdated,
  transferTrackBetweenPlaylists as transferTrackApi,
  renamePlaylist as renamePlaylistApi,
  updatePlaylistDetails as updatePlaylistDetailsApi,
} from "../services/tauriBridge";
import type {
  AudioTrackItem,
  LibraryIndexExportResult,
  LibraryIndexFormat,
  M3u8ExportResult,
  M3u8TargetMode,
  Playlist,
  PlaylistTrackInput,
} from "../types/track";

const BROWSER_PLAYLISTS_KEY = "tagcrate_browser_playlists_v1";

function extractFileStem(fileName: string): string {
  const dot = fileName.lastIndexOf(".");
  return dot > 0 ? fileName.slice(0, dot) : fileName;
}

function makeBrowserId(): string {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID();
  }
  return `pl_${Date.now()}_${Math.random().toString(16).slice(2)}`;
}

function readBrowserPlaylists(): Playlist[] {
  try {
    const raw = window.localStorage.getItem(BROWSER_PLAYLISTS_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    return Array.isArray(parsed) ? (parsed as Playlist[]) : [];
  } catch {
    return [];
  }
}

function writeBrowserPlaylists(next: Playlist[]) {
  try {
    window.localStorage.setItem(BROWSER_PLAYLISTS_KEY, JSON.stringify(next));
  } catch {
    // Ignore storage quota errors in browser preview
  }
}

export function toPlaylistTrackInput(track: AudioTrackItem): PlaylistTrackInput {
  const meta = track.metadata;
  return {
    filePath: track.exportedPath ?? track.sourcePath,
    title: meta?.title?.trim() || extractFileStem(track.fileName),
    artist: meta?.artist?.trim() || "Artiste inconnu",
    album: meta?.album?.trim() || "",
    durationSecs: track.durationSecs,
    format: track.extension || "AUDIO",
    bpm: meta?.bpm,
    initialKey: meta?.initialKey ?? meta?.camelotKey ?? meta?.musicalKey,
    artworkUrl: meta?.artworkUrl,
    localArtworkPath: track.localArtworkPath,
    embeddedArtworkPath: track.embeddedArtworkPath,
  };
}

function formatError(err: unknown, fallback: string): string {
  if (err instanceof Error && err.message.trim()) return err.message;
  if (typeof err === "string" && err.trim()) return err;
  return fallback;
}

export function usePlaylists() {
  const [playlists, setPlaylists] = useState<Playlist[]>([]);
  const playlistsRef = useRef<Playlist[]>([]);
  playlistsRef.current = playlists;
  const [selectedPlaylistId, setSelectedPlaylistId] = useState<string | null>(
    null,
  );
  const [isLoading, setIsLoading] = useState(true);
  const [isExporting, setIsExporting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const commitPlaylists = useCallback((next: Playlist[]) => {
    playlistsRef.current = next;
    setPlaylists(next);
  }, []);

  const syncSelection = useCallback((next: Playlist[]) => {
    setSelectedPlaylistId((prev) => {
      if (prev && next.some((p) => p.id === prev)) return prev;
      return next[0]?.id ?? null;
    });
  }, []);

  const refreshPlaylists = useCallback(async () => {
    setIsLoading(true);
    try {
      const next = isTauriEnvironment()
        ? await listPlaylistsApi()
        : readBrowserPlaylists();
      commitPlaylists(next);
      syncSelection(next);
      setError(null);
    } catch (err) {
      setError(formatError(err, "Impossible de charger les playlists."));
    } finally {
      setIsLoading(false);
    }
  }, [commitPlaylists, syncSelection]);

  useEffect(() => {
    void refreshPlaylists();
  }, [refreshPlaylists]);

  // Rafraîchit instantanément la vue Playlists quand le serveur MCP crée ou édite une playlist
  useEffect(() => {
    if (!isTauriEnvironment()) return;
    let active = true;
    let unlisten: (() => void) | null = null;
    subscribeToPlaylistsUpdated(() => {
      if (active) {
        void refreshPlaylists();
      }
    })
      .then((fn) => {
        if (!active) {
          fn();
        } else {
          unlisten = fn;
        }
      })
      .catch(() => {
        // Ignore if event bridge unavailable
      });
    return () => {
      active = false;
      if (unlisten) unlisten();
    };
  }, [refreshPlaylists]);

  const createPlaylist = useCallback(
    async (name: string, description?: string): Promise<Playlist | null> => {
      const cleanName = name.trim();
      if (!cleanName) return null;
      setError(null);
      try {
        let created: Playlist;
        if (isTauriEnvironment()) {
          created = await createPlaylistApi(cleanName, description);
          commitPlaylists([...playlistsRef.current, created]);
        } else {
          const now = Date.now();
          created = {
            id: makeBrowserId(),
            name: cleanName,
            description: description?.trim() || undefined,
            order: playlistsRef.current.length,
            createdAt: now,
            updatedAt: now,
            tracks: [],
          };
          const next = [...playlistsRef.current, created];
          writeBrowserPlaylists(next);
          commitPlaylists(next);
        }
        setSelectedPlaylistId(created.id);
        return created;
      } catch (err) {
        setError(formatError(err, "Impossible de créer la playlist."));
        return null;
      }
    },
    [commitPlaylists],
  );

  const renamePlaylist = useCallback(
    async (
      playlistId: string,
      name: string,
      description?: string,
    ): Promise<Playlist | null> => {
      const cleanName = name.trim();
      if (!cleanName) return null;
      setError(null);
      try {
        let updated: Playlist;
        if (isTauriEnvironment()) {
          updated = await renamePlaylistApi(playlistId, cleanName, description);
          setPlaylists((prev) =>
            prev.map((p) => (p.id === playlistId ? updated : p)),
          );
        } else {
          const next = playlists.map((p) =>
            p.id === playlistId
              ? {
                  ...p,
                  name: cleanName,
                  description:
                    description !== undefined
                      ? description.trim() || undefined
                      : p.description,
                  updatedAt: Date.now(),
                }
              : p,
          );
          const found = next.find((p) => p.id === playlistId);
          if (!found) return null;
          updated = found;
          writeBrowserPlaylists(next);
          setPlaylists(next);
        }
        return updated;
      } catch (err) {
        setError(formatError(err, "Impossible de renommer la playlist."));
        return null;
      }
    },
    [playlists],
  );

  const updatePlaylistDetails = useCallback(
    async (
      playlistId: string,
      name: string,
      description: string | null,
    ): Promise<Playlist | null> => {
      const cleanName = name.trim();
      if (!cleanName) return null;
      const cleanDescription = description?.trim() ? description.trim() : null;
      setError(null);
      try {
        let updated: Playlist;
        if (isTauriEnvironment()) {
          updated = await updatePlaylistDetailsApi(
            playlistId,
            cleanName,
            cleanDescription,
          );
          commitPlaylists(
            playlistsRef.current.map((p) => (p.id === playlistId ? updated : p)),
          );
        } else {
          const next = playlistsRef.current.map((p) =>
            p.id === playlistId
              ? {
                  ...p,
                  name: cleanName,
                  description: cleanDescription ?? undefined,
                  updatedAt: Date.now(),
                }
              : p,
          );
          const found = next.find((p) => p.id === playlistId);
          if (!found) return null;
          updated = found;
          writeBrowserPlaylists(next);
          commitPlaylists(next);
        }
        return updated;
      } catch (err) {
        setError(
          formatError(err, "Impossible de mettre à jour la playlist."),
        );
        return null;
      }
    },
    [commitPlaylists],
  );

  const setPlaylistCover = useCallback(
    async (
      playlistId: string,
      sourceImagePath: string,
    ): Promise<Playlist | null> => {
      if (!isTauriEnvironment()) {
        setError(
          "La personnalisation de pochette nécessite l'application desktop Tauri.",
        );
        return null;
      }
      setError(null);
      try {
        const updated = await setPlaylistCoverApi(playlistId, sourceImagePath);
        commitPlaylists(
          playlistsRef.current.map((p) => (p.id === playlistId ? updated : p)),
        );
        return updated;
      } catch (err) {
        setError(
          formatError(
            err,
            "Impossible d'enregistrer la photo de couverture.",
          ),
        );
        return null;
      }
    },
    [commitPlaylists],
  );

  const clearPlaylistCover = useCallback(
    async (playlistId: string): Promise<Playlist | null> => {
      setError(null);
      try {
        let updated: Playlist;
        if (isTauriEnvironment()) {
          updated = await clearPlaylistCoverApi(playlistId);
          commitPlaylists(
            playlistsRef.current.map((p) => (p.id === playlistId ? updated : p)),
          );
        } else {
          const next = playlistsRef.current.map((p) =>
            p.id === playlistId
              ? { ...p, coverPath: undefined, updatedAt: Date.now() }
              : p,
          );
          const found = next.find((p) => p.id === playlistId);
          if (!found) return null;
          updated = found;
          writeBrowserPlaylists(next);
          commitPlaylists(next);
        }
        return updated;
      } catch (err) {
        setError(
          formatError(
            err,
            "Impossible de réinitialiser la photo de couverture.",
          ),
        );
        return null;
      }
    },
    [commitPlaylists],
  );

  const deletePlaylist = useCallback(
    async (playlistId: string): Promise<boolean> => {
      setError(null);
      try {
        let next: Playlist[];
        if (isTauriEnvironment()) {
          next = await deletePlaylistApi(playlistId);
        } else {
          next = playlists
            .filter((p) => p.id !== playlistId)
            .map((p, idx) => ({ ...p, order: idx }));
          writeBrowserPlaylists(next);
        }
        setPlaylists(next);
        syncSelection(next);
        return true;
      } catch (err) {
        setError(formatError(err, "Impossible de supprimer la playlist."));
        return false;
      }
    },
    [playlists, syncSelection],
  );

  const reorderPlaylists = useCallback(
    async (orderedIds: string[]): Promise<boolean> => {
      setError(null);
      // Optimistic update for fluid Apple-style 1:1 reorder
      setPlaylists((prev) => {
        const byId = new Map(prev.map((p) => [p.id, p]));
        const next: Playlist[] = [];
        for (const id of orderedIds) {
          const item = byId.get(id);
          if (item) {
            next.push(item);
            byId.delete(id);
          }
        }
        for (const item of byId.values()) {
          next.push(item);
        }
        return next.map((p, idx) => ({ ...p, order: idx }));
      });

      try {
        if (isTauriEnvironment()) {
          const persisted = await reorderPlaylistsApi(orderedIds);
          setPlaylists(persisted);
        } else {
          const byId = new Map(playlists.map((p) => [p.id, p]));
          const next: Playlist[] = [];
          for (const id of orderedIds) {
            const item = byId.get(id);
            if (item) {
              next.push(item);
              byId.delete(id);
            }
          }
          for (const item of byId.values()) next.push(item);
          writeBrowserPlaylists(next.map((p, idx) => ({ ...p, order: idx })));
        }
        return true;
      } catch (err) {
        setError(formatError(err, "Impossible de réorganiser les playlists."));
        await refreshPlaylists();
        return false;
      }
    },
    [playlists, refreshPlaylists],
  );

  const addTracksToPlaylist = useCallback(
    async (
      playlistId: string,
      tracks: PlaylistTrackInput[],
    ): Promise<{ playlist: Playlist; addedCount: number } | null> => {
      if (tracks.length === 0) return null;
      setError(null);
      const beforeCount =
        playlistsRef.current.find((p) => p.id === playlistId)?.tracks.length ?? 0;
      try {
        let updated: Playlist;
        if (isTauriEnvironment()) {
          updated = await addTracksToPlaylistApi(playlistId, tracks);
          commitPlaylists(
            playlistsRef.current.map((p) => (p.id === playlistId ? updated : p)),
          );
        } else {
          const next = playlistsRef.current.map((p) => {
            if (p.id !== playlistId) return p;
            const existing = new Set(p.tracks.map((t) => t.filePath));
            const additions = tracks
              .filter((t) => t.filePath.trim() && !existing.has(t.filePath))
              .map((t) => ({
                ...t,
                id: makeBrowserId(),
                format: t.format.toUpperCase(),
              }));
            return {
              ...p,
              updatedAt: Date.now(),
              tracks: [...p.tracks, ...additions],
            };
          });
          const found = next.find((p) => p.id === playlistId);
          if (!found) return null;
          updated = found;
          writeBrowserPlaylists(next);
          commitPlaylists(next);
        }
        const addedCount = Math.max(0, updated.tracks.length - beforeCount);
        return { playlist: updated, addedCount };
      } catch (err) {
        setError(formatError(err, "Impossible d'ajouter ces pistes."));
        return null;
      }
    },
    [commitPlaylists],
  );

  const removeTrackFromPlaylist = useCallback(
    async (playlistId: string, trackEntryId: string): Promise<boolean> => {
      setError(null);
      try {
        if (isTauriEnvironment()) {
          const updated = await removeTrackFromPlaylistApi(
            playlistId,
            trackEntryId,
          );
          setPlaylists((prev) =>
            prev.map((p) => (p.id === playlistId ? updated : p)),
          );
        } else {
          const next = playlists.map((p) =>
            p.id === playlistId
              ? {
                  ...p,
                  updatedAt: Date.now(),
                  tracks: p.tracks.filter((t) => t.id !== trackEntryId),
                }
              : p,
          );
          writeBrowserPlaylists(next);
          setPlaylists(next);
        }
        return true;
      } catch (err) {
        setError(formatError(err, "Impossible de retirer cette piste."));
        return false;
      }
    },
    [playlists],
  );

  const reorderPlaylistTracks = useCallback(
    async (playlistId: string, orderedTrackIds: string[]): Promise<boolean> => {
      setError(null);
      setPlaylists((prev) =>
        prev.map((p) => {
          if (p.id !== playlistId) return p;
          const byId = new Map(p.tracks.map((t) => [t.id, t]));
          const nextTracks = [];
          for (const id of orderedTrackIds) {
            const item = byId.get(id);
            if (item) {
              nextTracks.push(item);
              byId.delete(id);
            }
          }
          for (const item of byId.values()) nextTracks.push(item);
          return { ...p, tracks: nextTracks };
        }),
      );

      try {
        if (isTauriEnvironment()) {
          const updated = await reorderPlaylistTracksApi(
            playlistId,
            orderedTrackIds,
          );
          setPlaylists((prev) =>
            prev.map((p) => (p.id === playlistId ? updated : p)),
          );
        } else {
          const next = playlists.map((p) => {
            if (p.id !== playlistId) return p;
            const byId = new Map(p.tracks.map((t) => [t.id, t]));
            const nextTracks = [];
            for (const id of orderedTrackIds) {
              const item = byId.get(id);
              if (item) {
                nextTracks.push(item);
                byId.delete(id);
              }
            }
            for (const item of byId.values()) nextTracks.push(item);
            return { ...p, tracks: nextTracks, updatedAt: Date.now() };
          });
          writeBrowserPlaylists(next);
        }
        return true;
      } catch (err) {
        setError(formatError(err, "Impossible de réorganiser les pistes."));
        await refreshPlaylists();
        return false;
      }
    },
    [playlists, refreshPlaylists],
  );

  const transferTrack = useCallback(
    async (
      sourcePlaylistId: string,
      targetPlaylistId: string,
      trackEntryId: string,
      copy: boolean,
    ): Promise<boolean> => {
      if (sourcePlaylistId === targetPlaylistId) return false;
      setError(null);
      try {
        if (isTauriEnvironment()) {
          const next = await transferTrackApi(
            sourcePlaylistId,
            targetPlaylistId,
            trackEntryId,
            copy,
          );
          setPlaylists(next);
        } else {
          const source = playlists.find((p) => p.id === sourcePlaylistId);
          const item = source?.tracks.find((t) => t.id === trackEntryId);
          if (!item) return false;
          const next = playlists.map((p) => {
            if (p.id === sourcePlaylistId && !copy) {
              return {
                ...p,
                updatedAt: Date.now(),
                tracks: p.tracks.filter((t) => t.id !== trackEntryId),
              };
            }
            if (p.id === targetPlaylistId) {
              const exists = p.tracks.some((t) => t.filePath === item.filePath);
              if (exists) return p;
              return {
                ...p,
                updatedAt: Date.now(),
                tracks: [...p.tracks, { ...item, id: makeBrowserId() }],
              };
            }
            return p;
          });
          writeBrowserPlaylists(next);
          setPlaylists(next);
        }
        return true;
      } catch (err) {
        setError(formatError(err, "Impossible de transférer cette piste."));
        return false;
      }
    },
    [playlists],
  );

  const exportM3u8 = useCallback(
    async (options: {
      playlistId?: string | null;
      mode: M3u8TargetMode;
      targetDir?: string | null;
      exportDir?: string | null;
    }): Promise<M3u8ExportResult | null> => {
      if (!isTauriEnvironment()) {
        setError("L'export .m3u8 nécessite l'application desktop Tauri.");
        return null;
      }
      setError(null);
      setIsExporting(true);
      try {
        return await exportPlaylistM3u8Api(options);
      } catch (err) {
        setError(formatError(err, "Échec de l'export .m3u8."));
        return null;
      } finally {
        setIsExporting(false);
      }
    },
    [],
  );

  const exportIndex = useCallback(
    async (options: {
      tracks: AudioTrackItem[];
      format: LibraryIndexFormat;
      targetDir?: string | null;
      exportDir?: string | null;
    }): Promise<LibraryIndexExportResult | null> => {
      if (!isTauriEnvironment()) {
        setError("L'export d'index nécessite l'application desktop Tauri.");
        return null;
      }
      setError(null);
      setIsExporting(true);
      try {
        return await exportLibraryIndexApi(options);
      } catch (err) {
        setError(formatError(err, "Échec de l'export de l'index."));
        return null;
      } finally {
        setIsExporting(false);
      }
    },
    [],
  );

  return {
    playlists,
    selectedPlaylistId,
    setSelectedPlaylistId,
    isLoading,
    isExporting,
    error,
    clearError: useCallback(() => setError(null), []),
    refreshPlaylists,
    createPlaylist,
    renamePlaylist,
    updatePlaylistDetails,
    setPlaylistCover,
    clearPlaylistCover,
    deletePlaylist,
    reorderPlaylists,
    addTracksToPlaylist,
    removeTrackFromPlaylist,
    reorderPlaylistTracks,
    transferTrack,
    exportM3u8,
    exportIndex,
  };
}
