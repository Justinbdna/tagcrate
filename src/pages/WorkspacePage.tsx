import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AlertCircle, X } from "lucide-react";
import { DragOverlay } from "../components/dropzone/DragOverlay";
import { DropZoneCard } from "../components/dropzone/DropZoneCard";
import { DuplicateComparatorView } from "../components/duplicates/DuplicateComparatorView";
import { GlassShell } from "../components/layout/GlassShell";
import { Sidebar } from "../components/layout/Sidebar";
import { TopBar } from "../components/layout/TopBar";
import { NetworkResilienceModal } from "../components/modals/NetworkResilienceModal";
import { SessionResumeModal } from "../components/modals/SessionResumeModal";
import { WelcomeDepsModal } from "../components/modals/WelcomeDepsModal";
import { FloatingActionDock } from "../components/progress/FloatingActionDock";
import { PlaylistsView } from "../components/playlists/PlaylistsView";
import { ReviewQueueView } from "../components/review/ReviewQueueView";
import { SettingsView } from "../components/settings/SettingsView";
import { TrackQueueList } from "../components/tracks/TrackQueueList";
import { DependencyBanner } from "../components/ui/DependencyBanner";
import {
  ToastNotification,
  type ToastPayload,
} from "../components/ui/ToastNotification";
import { useAppHealth } from "../hooks/useAppHealth";
import { usePlaylists, toPlaylistTrackInput } from "../hooks/usePlaylists";
import { useTheme } from "../hooks/useTheme";
import { useTrackLibrary } from "../hooks/useTrackLibrary";
import {
  checkDependencyUpdates,
  checkRuntimeDependencies,
  disconnectMcpClient,
  getDefaultExportDirectory,
  getMcpStatus,
  installOrUpdateDependency,
  isTauriEnvironment,
  openExportDirectoryDialog,
  openPlaylistExportDirDialog,
  removeManagedDependency,
  revealInFileManager,
  startMcpServer,
  stopMcpServer,
  subscribeToDependencyProgress,
  subscribeToMcpStatus,
  subscribeToPlaylistsUpdated,
  syncMcpLibrarySnapshot,
} from "../services/tauriBridge";
import type {
  AppView,
  AudioNormalizationMode,
  AudioTrackItem,
  DependencyProgressEvent,
  DependencyTool,
  ExportFormatMode,
  ExportMode,
  HardwareProfile,
  KeyFormat,
  LibraryIndexFormat,
  M3u8TargetMode,
  McpServerStatus,
  ManualExportResult,
  RuntimeDependenciesStatus,
  RuntimeDependencyUpdates,
  TrackMetadata,
} from "../types/track";

const FORMAT_STORAGE_KEY = "tagcrate_format_mode";
const PROFILE_STORAGE_KEY = "tagcrate_hardware_profile";
const NORMALIZATION_STORAGE_KEY = "tagcrate_normalization_mode";
const KEY_FORMAT_STORAGE_KEY = "tagcrate_key_format";
const PRO_DJ_MODE_STORAGE_KEY = "tagcrate_pro_dj_mode";
const EXPORT_DIR_STORAGE_KEY = "tagcrate_export_dir";
const WELCOME_DEPS_DISMISSED_KEY = "tagcrate_welcome_deps_dismissed";

const VALID_EXPORT_FORMATS: ReadonlySet<ExportFormatMode> = new Set([
  "passthrough",
  "force_mp3",
  "mp3_192",
  "mp3_128",
  "aac_256",
]);

export function WorkspacePage() {
  const [activeView, setActiveView] = useState<AppView>("library");
  const [exportMode, setExportMode] = useState<ExportMode>("dynamic");
  const [customExportDir, setCustomExportDirState] = useState<string | null>(
    () => {
      const saved = window.localStorage.getItem(EXPORT_DIR_STORAGE_KEY)?.trim();
      return saved ? saved : null;
    },
  );
  const [defaultExportDir, setDefaultExportDir] = useState<string>(
    "Documents/TagCrate_Export",
  );
  const [formatMode, setFormatModeState] = useState<ExportFormatMode>(() => {
    const saved = window.localStorage.getItem(
      FORMAT_STORAGE_KEY,
    ) as ExportFormatMode | null;
    return saved && VALID_EXPORT_FORMATS.has(saved) ? saved : "passthrough";
  });
  const [proDjMode, setProDjModeState] = useState<boolean>(
    () => window.localStorage.getItem(PRO_DJ_MODE_STORAGE_KEY) === "1",
  );
  const [hardwareProfile, setHardwareProfileState] = useState<HardwareProfile>(
    () => {
      const saved = window.localStorage.getItem(PROFILE_STORAGE_KEY);
      if (saved === "ipod" || saved === "psp") return saved;
      return "standard";
    },
  );
  const [normalizationMode, setNormalizationModeState] =
    useState<AudioNormalizationMode>(() => {
      const saved = window.localStorage.getItem(NORMALIZATION_STORAGE_KEY);
      if (saved === "replay_gain" || saved === "loudnorm") return saved;
      return "off";
    });
  const [keyFormat, setKeyFormatState] = useState<KeyFormat>(() => {
    const saved = window.localStorage.getItem(KEY_FORMAT_STORAGE_KEY);
    return saved === "classic" ? "classic" : "camelot";
  });
  const [selectedReviewTrackId, setSelectedReviewTrackId] = useState<
    string | null
  >(null);
  const [selectedDuplicateGroupKey, setSelectedDuplicateGroupKey] = useState<
    string | null
  >(null);
  const [toast, setToast] = useState<ToastPayload | null>(null);
  const [depsStatus, setDepsStatus] =
    useState<RuntimeDependenciesStatus | null>(null);
  const [depsUpdates, setDepsUpdates] =
    useState<RuntimeDependencyUpdates | null>(null);
  const [isCheckingDepsUpdates, setIsCheckingDepsUpdates] = useState(false);
  const [depsBannerDismissed, setDepsBannerDismissed] = useState(false);
  const [welcomeDepsDismissed, setWelcomeDepsDismissed] = useState<boolean>(
    () => window.localStorage.getItem(WELCOME_DEPS_DISMISSED_KEY) === "1",
  );
  const [depsProgress, setDepsProgress] = useState<
    Partial<Record<DependencyTool, DependencyProgressEvent>>
  >({});
  const [installingTools, setInstallingTools] = useState<
    Partial<Record<DependencyTool, boolean>>
  >({});
  const installingToolsRef = useRef<Partial<Record<DependencyTool, boolean>>>(
    {},
  );
  const [depsError, setDepsError] = useState<string | null>(null);
  const [mcpStatus, setMcpStatus] = useState<McpServerStatus | null>(null);
  const [isTogglingMcp, setIsTogglingMcp] = useState(false);
  const [mcpError, setMcpError] = useState<string | null>(null);

  const setToolInstalling = useCallback(
    (tool: DependencyTool, value: boolean) => {
      installingToolsRef.current[tool] = value;
      setInstallingTools((prev) => ({ ...prev, [tool]: value }));
    },
    [],
  );

  const refreshRuntimeDependencies = useCallback(async () => {
    if (!isTauriEnvironment()) return null;
    try {
      const res = await checkRuntimeDependencies();
      setDepsStatus(res);
      return res;
    } catch {
      // Non-blocking startup diagnostic
      return null;
    }
  }, []);

  const refreshDependencyUpdates = useCallback(async () => {
    if (!isTauriEnvironment()) return;
    setIsCheckingDepsUpdates(true);
    try {
      const updates = await checkDependencyUpdates();
      setDepsUpdates(updates);
    } catch {
      // Fallback silencieux si hors-ligne
    } finally {
      setIsCheckingDepsUpdates(false);
    }
  }, []);

  useEffect(() => {
    if (!isTauriEnvironment()) return;
    let active = true;
    let unlistenDeps: (() => void) | null = null;

    void refreshRuntimeDependencies().then(() => {
      if (active) {
        void refreshDependencyUpdates();
      }
    });

    subscribeToDependencyProgress((event) => {
      if (!active) return;
      setDepsProgress((prev) => ({
        ...prev,
        [event.tool]: event,
      }));
    })
      .then((unlisten) => {
        if (!active) {
          unlisten();
        } else {
          unlistenDeps = unlisten;
        }
      })
      .catch(() => {
        // Ignore if event bridge unavailable
      });

    getDefaultExportDirectory()
      .then((dir) => {
        if (active && dir.trim()) setDefaultExportDir(dir);
      })
      .catch(() => {
        // Fallback label already set
      });

    return () => {
      active = false;
      if (unlistenDeps) unlistenDeps();
    };
  }, [refreshRuntimeDependencies, refreshDependencyUpdates]);

  const handleInstallDependency = useCallback(
    async (
      tool: DependencyTool,
      options?: { silentToast?: boolean },
    ): Promise<boolean> => {
      if (!isTauriEnvironment()) return false;
      if (installingToolsRef.current[tool]) return false;

      setDepsError(null);
      setToolInstalling(tool, true);
      try {
        const updated = await installOrUpdateDependency(tool);
        await refreshRuntimeDependencies();
        setDepsUpdates((prev) => {
          if (!prev) return prev;
          const field = tool === "ffmpeg" ? "ffmpeg" : "ytdlp";
          return {
            ...prev,
            [field]: {
              ...prev[field],
              installedVersion: updated.version ?? prev[field].installedVersion,
              updateAvailable: false,
            },
          };
        });
        await refreshDependencyUpdates();
        if (!options?.silentToast) {
          const label = tool === "ffmpeg" ? "FFmpeg" : "yt-dlp";
          const versionText = updated.version ? ` v${updated.version}` : "";
          setToast({
            id: Date.now(),
            message: `${label}${versionText} installé localement`,
          });
        }
        return true;
      } catch (err) {
        const msg =
          err instanceof Error
            ? err.message
            : typeof err === "string"
              ? err
              : `Échec de l'installation de ${tool}.`;
        setDepsError(msg);
        return false;
      } finally {
        setToolInstalling(tool, false);
      }
    },
    [refreshRuntimeDependencies, refreshDependencyUpdates, setToolInstalling],
  );

  const handleRemoveManagedDependency = useCallback(
    async (tool: DependencyTool) => {
      if (!isTauriEnvironment()) return;
      if (installingToolsRef.current[tool]) return;

      setDepsError(null);
      try {
        const nextStatus = await removeManagedDependency(tool);
        await refreshRuntimeDependencies();
        void refreshDependencyUpdates();
        const label = tool === "ffmpeg" ? "FFmpeg" : "yt-dlp";
        setToast({
          id: Date.now(),
          message:
            nextStatus.source === "system"
              ? `${label} intégré supprimé — retour sur la version système`
              : `${label} intégré supprimé`,
        });
      } catch (err) {
        const msg =
          err instanceof Error
            ? err.message
            : typeof err === "string"
              ? err
              : `Impossible de supprimer ${tool}.`;
        setDepsError(msg);
      }
    },
    [refreshRuntimeDependencies, refreshDependencyUpdates],
  );

  const handleInstallMissingDependencies = useCallback(async () => {
    if (!depsStatus) return;
    const toInstall: DependencyTool[] = [];
    if (!depsStatus.ffmpeg.available && !installingToolsRef.current.ffmpeg) {
      toInstall.push("ffmpeg");
    }
    if (
      !depsStatus.ytdlp.available &&
      !installingToolsRef.current["yt-dlp"]
    ) {
      toInstall.push("yt-dlp");
    }
    if (toInstall.length === 0) return;

    setDepsError(null);
    const results = await Promise.all(
      toInstall.map((tool) =>
        handleInstallDependency(tool, { silentToast: true }),
      ),
    );
    const latest = await refreshRuntimeDependencies();

    if (results.every(Boolean) && latest?.allAvailable) {
      setToast({
        id: Date.now(),
        message:
          toInstall.length > 1
            ? "FFmpeg et yt-dlp installés — TagCrate est prêt"
            : `${toInstall[0] === "ffmpeg" ? "FFmpeg" : "yt-dlp"} installé localement`,
      });
    }
  }, [depsStatus, handleInstallDependency, refreshRuntimeDependencies]);

  const handleDismissWelcomeDepsLater = useCallback(() => {
    setWelcomeDepsDismissed(true);
    window.localStorage.setItem(WELCOME_DEPS_DISMISSED_KEY, "1");
  }, []);

  const setCustomExportDir = useCallback((dir: string | null) => {
    const cleaned = dir?.trim() ? dir.trim() : null;
    setCustomExportDirState(cleaned);
    if (cleaned) {
      window.localStorage.setItem(EXPORT_DIR_STORAGE_KEY, cleaned);
    } else {
      window.localStorage.removeItem(EXPORT_DIR_STORAGE_KEY);
    }
  }, []);

  const setFormatMode = useCallback((mode: ExportFormatMode) => {
    setFormatModeState(mode);
    window.localStorage.setItem(FORMAT_STORAGE_KEY, mode);
  }, []);

  const setHardwareProfile = useCallback((profile: HardwareProfile) => {
    setHardwareProfileState(profile);
    window.localStorage.setItem(PROFILE_STORAGE_KEY, profile);
  }, []);

  const setNormalizationMode = useCallback((mode: AudioNormalizationMode) => {
    setNormalizationModeState(mode);
    window.localStorage.setItem(NORMALIZATION_STORAGE_KEY, mode);
  }, []);

  const setKeyFormat = useCallback((format: KeyFormat) => {
    setKeyFormatState(format);
    window.localStorage.setItem(KEY_FORMAT_STORAGE_KEY, format);
  }, []);

  const setProDjMode = useCallback((enabled: boolean) => {
    setProDjModeState(enabled);
    window.localStorage.setItem(PRO_DJ_MODE_STORAGE_KEY, enabled ? "1" : "0");
  }, []);

  const activeExportDir = customExportDir ?? defaultExportDir;

  const { health } = useAppHealth();
  const playlistsState = usePlaylists();
  const { theme, setTheme, toggleTheme, glassTint, setGlassTint } = useTheme();
  const library = useTrackLibrary(
    exportMode,
    setExportMode,
    formatMode,
    hardwareProfile,
    customExportDir,
    setCustomExportDir,
    normalizationMode,
    keyFormat,
  );

  const isFocusMode = activeView === "review" || activeView === "duplicates";

  const showToast = useCallback(
    (
      message: string,
      action?: { actionLabel: string; onAction: () => void },
    ) => {
      setToast({
        id: Date.now(),
        message,
        actionLabel: action?.actionLabel,
        onAction: action?.onAction,
      });
    },
    [],
  );

  // Statut temps réel du serveur MCP local + notifications playlists MCP
  useEffect(() => {
    if (!isTauriEnvironment()) return;
    let active = true;
    let unlistenMcp: (() => void) | null = null;
    let unlistenPlaylists: (() => void) | null = null;

    getMcpStatus()
      .then((status) => {
        if (active) setMcpStatus(status);
      })
      .catch(() => {
        // Non-blocking startup read
      });

    subscribeToMcpStatus((status) => {
      if (active) setMcpStatus(status);
    })
      .then((fn) => {
        if (!active) fn();
        else unlistenMcp = fn;
      })
      .catch(() => {});

    subscribeToPlaylistsUpdated((evt) => {
      if (!active) return;
      const msg =
        evt.reason === "created"
          ? "Nouvelle playlist créée via MCP"
          : evt.reason === "reordered"
            ? "Ordre d'une playlist mis à jour via MCP"
            : "Playlist mise à jour via MCP";
      setToast({
        id: Date.now(),
        message: msg,
        actionLabel: "Voir",
        onAction: () => {
          playlistsState.setSelectedPlaylistId(evt.playlistId);
          setActiveView("playlists");
        },
      });
    })
      .then((fn) => {
        if (!active) fn();
        else unlistenPlaylists = fn;
      })
      .catch(() => {});

    return () => {
      active = false;
      if (unlistenMcp) unlistenMcp();
      if (unlistenPlaylists) unlistenPlaylists();
    };
  }, [playlistsState.setSelectedPlaylistId]);

  // Synchronisation automatique et non bloquante de la bibliothèque vers l'index MCP
  useEffect(() => {
    if (!isTauriEnvironment()) return;
    const timer = window.setTimeout(() => {
      void syncMcpLibrarySnapshot(library.tracks).catch(() => {
        // Non-blocking background snapshot sync
      });
    }, 200);
    return () => {
      window.clearTimeout(timer);
    };
  }, [library.tracks]);

  const handleToggleMcpServer = useCallback(
    async (enable: boolean) => {
      if (!isTauriEnvironment() || isTogglingMcp) return;
      setMcpError(null);
      setIsTogglingMcp(true);
      try {
        if (enable) {
          await syncMcpLibrarySnapshot(library.tracks);
          const next = await startMcpServer();
          setMcpStatus(next);
          showToast(
            `Serveur MCP démarré sur 127.0.0.1:${next.port ?? 47832}`,
          );
        } else {
          const next = await stopMcpServer();
          setMcpStatus(next);
          showToast("Serveur MCP arrêté");
        }
      } catch (err) {
        const msg =
          err instanceof Error
            ? err.message
            : typeof err === "string"
              ? err
              : "Impossible de modifier l'état du serveur MCP.";
        setMcpError(msg);
      } finally {
        setIsTogglingMcp(false);
      }
    },
    [isTogglingMcp, library.tracks, showToast],
  );

  const handleDisconnectMcpClient = useCallback(
    async (sessionId: string) => {
      if (!isTauriEnvironment()) return;
      setMcpError(null);
      try {
        const next = await disconnectMcpClient(sessionId);
        setMcpStatus(next);
        showToast("Client MCP déconnecté");
      } catch (err) {
        const msg =
          err instanceof Error
            ? err.message
            : typeof err === "string"
              ? err
              : "Impossible de déconnecter le client MCP.";
        setMcpError(msg);
      }
    },
    [showToast],
  );

  const handleCopyMcpConfig = useCallback(
    (snippet: string) => {
      if (navigator.clipboard?.writeText) {
        void navigator.clipboard
          .writeText(snippet)
          .then(() => showToast("Configuration MCP copiée dans le presse-papiers"))
          .catch(() => setMcpError("Impossible de copier dans le presse-papiers."));
      }
    },
    [showToast],
  );

  const buildExportToastAction = useCallback(
    (completedCount: number, lastExportedPath?: string) => ({
      actionLabel: "Voir",
      onAction: () => {
        if (completedCount === 1 && lastExportedPath) {
          void library.revealExportedFile(lastExportedPath);
        } else {
          void library.openExportFolder();
        }
      },
    }),
    [library.openExportFolder, library.revealExportedFile],
  );

  const handlePickExportDir = useCallback(async () => {
    if (!isTauriEnvironment()) return;
    try {
      const picked = await openExportDirectoryDialog();
      if (picked) {
        setCustomExportDir(picked);
        showToast("Dossier d'export mis à jour");
      }
    } catch {
      // Ignore canceled dialog
    }
  }, [setCustomExportDir, showToast]);

  const handleResetExportDir = useCallback(() => {
    setCustomExportDir(null);
    showToast("Dossier d'export réinitialisé par défaut");
  }, [setCustomExportDir, showToast]);

  const handleLookupTrack = useCallback(
    (id: string) => {
      void library.lookupTrack(id);
    },
    [library.lookupTrack],
  );

  const handleRevealExportedFile = useCallback(
    (path: string) => {
      void library.revealExportedFile(path);
    },
    [library.revealExportedFile],
  );

  const openTrackInReview = useCallback((trackId: string) => {
    setSelectedReviewTrackId(trackId);
    setActiveView("review");
  }, []);

  const openDuplicateComparator = useCallback((groupKey?: string) => {
    setSelectedDuplicateGroupKey(groupKey ?? null);
    setActiveView("duplicates");
  }, []);

  const reviewTracks = useMemo(
    () =>
      library.tracks.filter(
        (t) => t.status === "needs_review" || t.status === "failed",
      ),
    [library.tracks],
  );

  const editorTracks = useMemo(() => {
    if (!selectedReviewTrackId) return reviewTracks;
    const isInReview = reviewTracks.some((t) => t.id === selectedReviewTrackId);
    if (isInReview) return reviewTracks;
    const selectedFreeEdit = library.tracks.find(
      (t) => t.id === selectedReviewTrackId,
    );
    return selectedFreeEdit
      ? [selectedFreeEdit, ...reviewTracks]
      : reviewTracks;
  }, [library.tracks, reviewTracks, selectedReviewTrackId]);

  const handleRunBatchExport = useCallback(
    async (options?: { forceAll?: boolean }) => {
      const summary = await library.startBatchPipeline(exportMode, options);
      if (summary && !summary.interruptedByNetwork && summary.completedCount > 0) {
        showToast(
          `Export terminé — ${summary.completedCount} piste${summary.completedCount > 1 ? "s" : ""} exportée${summary.completedCount > 1 ? "s" : ""}`,
          buildExportToastAction(
            summary.completedCount,
            summary.lastExportedPath,
          ),
        );
      }
    },
    [
      buildExportToastAction,
      exportMode,
      library.startBatchPipeline,
      showToast,
    ],
  );

  const handleResumeSession = useCallback(async () => {
    const resumed = await library.resumePreviousSession();
    if (resumed) {
      showToast("Session précédente restaurée");
    }
  }, [library.resumePreviousSession, showToast]);

  const handleStartNewSession = useCallback(async () => {
    await library.startNewSession();
    showToast("Nouvelle session démarrée");
  }, [library.startNewSession, showToast]);

  const handleRetryInterruptedBatch = useCallback(async () => {
    const summary = await library.retryInterruptedBatch();
    if (
      summary &&
      !summary.interruptedByNetwork &&
      summary.exportDirectory &&
      summary.completedCount > 0
    ) {
      showToast(
        `Export terminé — ${summary.completedCount} piste${summary.completedCount > 1 ? "s" : ""} exportée${summary.completedCount > 1 ? "s" : ""}`,
        buildExportToastAction(
          summary.completedCount,
          summary.lastExportedPath,
        ),
      );
    }
  }, [buildExportToastAction, library.retryInterruptedBatch, showToast]);

  const handleExportReadyFromInterruption = useCallback(async () => {
    const summary = await library.exportReadyTracksFromInterruption();
    if (summary && summary.completedCount > 0) {
      showToast(
        `Export partiel terminé — ${summary.completedCount} piste${summary.completedCount > 1 ? "s" : ""} exportée${summary.completedCount > 1 ? "s" : ""}`,
        buildExportToastAction(
          summary.completedCount,
          summary.lastExportedPath,
        ),
      );
    }
  }, [
    buildExportToastAction,
    library.exportReadyTracksFromInterruption,
    showToast,
  ]);

  const handleTrackValidatedFromReview = useCallback(
    (trackId: string, metadata: TrackMetadata, localArtworkPath?: string) => {
      const wasInReviewQueue = reviewTracks.some((t) => t.id === trackId);
      const remainingList = reviewTracks.filter((t) => t.id !== trackId);
      library.validateTrackFromReview(trackId, metadata, localArtworkPath);

      if (!wasInReviewQueue) {
        setSelectedReviewTrackId(null);
        setActiveView("library");
        showToast("Tags mis à jour — piste prête à exporter");
      } else if (remainingList.length > 0) {
        setSelectedReviewTrackId(remainingList[0].id);
        showToast("Tags validés — piste prête à exporter");
      } else {
        setSelectedReviewTrackId(null);
        setActiveView("library");
        showToast(
          library.isRunningBatch
            ? "Tags validés — analyse du lot en cours…"
            : "File de révision terminée — pistes prêtes à exporter",
        );
      }
    },
    [
      library.isRunningBatch,
      library.validateTrackFromReview,
      reviewTracks,
      showToast,
    ],
  );

  const handleTrackResolvedFromReview = useCallback(
    (trackId: string, result: ManualExportResult, localArtworkPath?: string) => {
      const wasInReviewQueue = reviewTracks.some((t) => t.id === trackId);
      const remainingList = reviewTracks.filter((t) => t.id !== trackId);
      library.resolveTrackFromReview(trackId, result, localArtworkPath);

      const revealAction = buildExportToastAction(1, result.exportedPath);
      if (wasInReviewQueue && remainingList.length === 0) {
        setSelectedReviewTrackId(null);
        setActiveView("library");
        showToast(
          library.isRunningBatch
            ? "Export terminé — analyse du lot en cours…"
            : "File de révision terminée — toutes les pistes sont exportées",
          revealAction,
        );
      } else if (!wasInReviewQueue) {
        setSelectedReviewTrackId(null);
        setActiveView("library");
        showToast("Export terminé — 1 piste exportée", revealAction);
      } else {
        setSelectedReviewTrackId(remainingList[0].id);
        showToast("Export terminé — 1 piste exportée", revealAction);
      }
    },
    [
      buildExportToastAction,
      library.isRunningBatch,
      library.resolveTrackFromReview,
      reviewTracks,
      showToast,
    ],
  );

  const handleKeepDuplicateTrack = useCallback(
    (_keepId: string, dropId: string, keptLabel: string) => {
      library.removeTracks([dropId]);
      showToast(`${keptLabel} conservée — doublon retiré de la file`);
    },
    [library.removeTracks, showToast],
  );

  const handleKeepBothDuplicates = useCallback(
    (idA: string, idB: string) => {
      library.dismissDuplicatePair(idA, idB);
      showToast("Les deux versions ont été conservées dans la file");
    },
    [library.dismissDuplicatePair, showToast],
  );

  const handleDeleteBothDuplicates = useCallback(
    (idA: string, idB: string) => {
      library.removeTracks([idA, idB]);
      showToast("Les deux pistes ont été retirées de la file");
    },
    [library.removeTracks, showToast],
  );

  const handleKeepSelectedDuplicates = useCallback(
    (keepIds: string[], dropIds: string[]) => {
      if (dropIds.length > 0) {
        library.removeTracks(dropIds);
      }
      if (keepIds.length >= 2) {
        library.dismissDuplicateGroup(keepIds);
      }
      const keptLabel = `${keepIds.length} piste${keepIds.length > 1 ? "s" : ""} conservée${keepIds.length > 1 ? "s" : ""}`;
      const droppedLabel =
        dropIds.length > 0
          ? ` — ${dropIds.length} retirée${dropIds.length > 1 ? "s" : ""} de la file`
          : "";
      showToast(`${keptLabel}${droppedLabel}`);
    },
    [library.dismissDuplicateGroup, library.removeTracks, showToast],
  );

  const handleKeepAllDuplicates = useCallback(
    (trackIds: string[]) => {
      library.dismissDuplicateGroup(trackIds);
      showToast(
        `Les ${trackIds.length} versions ont été conservées dans la file`,
      );
    },
    [library.dismissDuplicateGroup, showToast],
  );

  const handleDeleteAllDuplicates = useCallback(
    (trackIds: string[]) => {
      library.removeTracks(trackIds);
      showToast(
        `Les ${trackIds.length} pistes ont été retirées de la file`,
      );
    },
    [library.removeTracks, showToast],
  );

  const handleAddTracksToPlaylist = useCallback(
    async (playlistId: string, tracks: AudioTrackItem[]) => {
      const inputs = tracks.map(toPlaylistTrackInput);
      const res = await playlistsState.addTracksToPlaylist(playlistId, inputs);
      if (!res) return;
      if (res.addedCount === 0) {
        showToast(`Déjà présent dans « ${res.playlist.name} »`);
      } else {
        showToast(
          `${res.addedCount} piste${res.addedCount > 1 ? "s" : ""} ajoutée${res.addedCount > 1 ? "s" : ""} à « ${res.playlist.name} »`,
          {
            actionLabel: "Voir",
            onAction: () => {
              playlistsState.setSelectedPlaylistId(res.playlist.id);
              setActiveView("playlists");
            },
          },
        );
      }
    },
    [playlistsState.addTracksToPlaylist, playlistsState.setSelectedPlaylistId, showToast],
  );

  const handleCreatePlaylistAndAddTracks = useCallback(
    async (name: string, tracks: AudioTrackItem[]) => {
      const created = await playlistsState.createPlaylist(name);
      if (!created) return;
      const inputs = tracks.map(toPlaylistTrackInput);
      const res = await playlistsState.addTracksToPlaylist(created.id, inputs);
      const count = res?.addedCount ?? 0;
      showToast(
        count > 0
          ? `Playlist « ${created.name} » créée (${count} piste${count > 1 ? "s" : ""})`
          : `Playlist « ${created.name} » créée`,
        {
          actionLabel: "Voir",
          onAction: () => {
            playlistsState.setSelectedPlaylistId(created.id);
            setActiveView("playlists");
          },
        },
      );
    },
    [
      playlistsState.addTracksToPlaylist,
      playlistsState.createPlaylist,
      playlistsState.setSelectedPlaylistId,
      showToast,
    ],
  );

  const handleCreateAndTransferTrack = useCallback(
    async (
      sourcePlaylistId: string,
      trackEntryId: string,
      newPlaylistName: string,
      copy: boolean,
    ) => {
      const created = await playlistsState.createPlaylist(newPlaylistName);
      if (!created) return;
      const ok = await playlistsState.transferTrack(
        sourcePlaylistId,
        created.id,
        trackEntryId,
        copy,
      );
      if (ok) {
        showToast(
          `Piste ${copy ? "copiée" : "déplacée"} vers « ${created.name} »`,
        );
      }
    },
    [playlistsState.createPlaylist, playlistsState.transferTrack, showToast],
  );

  const handleExportPlaylistM3u8 = useCallback(
    async (options: {
      playlistId?: string | null;
      mode: M3u8TargetMode;
      chooseFolder?: boolean;
    }) => {
      let targetDir: string | null = null;
      if (options.chooseFolder) {
        try {
          targetDir = await openPlaylistExportDirDialog();
          if (!targetDir) return;
        } catch {
          return;
        }
      }
      const res = await playlistsState.exportM3u8({
        playlistId: options.playlistId,
        mode: options.mode,
        targetDir,
        exportDir: customExportDir,
      });
      if (!res) return;
      const modeLabel =
        res.mode === "psp_relative" ? "PSP / relatif" : "iTunes / Musique";
      showToast(
        `${res.exportedFiles.length} fichier${res.exportedFiles.length > 1 ? "s" : ""} .m3u8 exporté${res.exportedFiles.length > 1 ? "s" : ""} (${modeLabel})`,
        res.exportedFiles[0]
          ? {
              actionLabel: "Voir",
              onAction: () => {
                void revealInFileManager(res.exportedFiles[0]!);
              },
            }
          : undefined,
      );
    },
    [customExportDir, playlistsState.exportM3u8, showToast],
  );

  const handleExportLibraryIndex = useCallback(
    async (format: LibraryIndexFormat) => {
      const res = await playlistsState.exportIndex({
        tracks: library.tracks,
        format,
        exportDir: customExportDir,
      });
      if (!res) return;
      showToast(
        `Index ${format.toUpperCase()} exporté (${res.entryCount} piste${res.entryCount > 1 ? "s" : ""})`,
        {
          actionLabel: "Voir",
          onAction: () => {
            void revealInFileManager(res.filePath);
          },
        },
      );
    },
    [customExportDir, library.tracks, playlistsState.exportIndex, showToast],
  );

  const hasMissingEssentialDep =
    depsStatus !== null &&
    (depsStatus.ffmpeg.source === "missing" ||
      depsStatus.ytdlp.source === "missing");

  const isWelcomeDepsOpen =
    hasMissingEssentialDep &&
    !welcomeDepsDismissed &&
    !(
      library.pendingSessionSummary?.hasSession &&
      library.pendingSessionSummary.isUnfinished
    );

  return (
    <GlassShell>
      {/* Hidden browser-only fallback inputs (inactive in Tauri desktop runtime) */}
      <input
        ref={library.browserFileInputRef}
        type="file"
        multiple
        accept=".mp3,.m4a,.aac,.flac,.wav"
        className="hidden"
        onChange={(e) => {
          if (e.target.files) library.importBrowserFiles(e.target.files);
          e.target.value = "";
        }}
      />
      <input
        ref={library.browserFolderInputRef}
        type="file"
        multiple
        {...({ webkitdirectory: "" } as Record<string, string>)}
        className="hidden"
        onChange={(e) => {
          if (e.target.files) library.importBrowserFiles(e.target.files);
          e.target.value = "";
        }}
      />

      {/* Full-window opaque Drag & Drop overlay */}
      <DragOverlay visible={library.isDraggingOver} />

      {/* Left Navigation Sidebar (hidden in Review & Duplicate Focus Modes) */}
      {!isFocusMode && (
        <Sidebar
          activeView={activeView}
          onSelectView={setActiveView}
          trackCount={library.tracks.length}
          playlistCount={playlistsState.playlists.length}
          reviewCount={library.reviewCount}
          duplicateGroupCount={library.duplicateGroups.length}
          health={health}
          exportDirPath={activeExportDir}
          onOpenExportFolder={() => void library.openExportFolder()}
        />
      )}

      {/* Main Column */}
      <main className="flex min-h-0 min-w-0 flex-1 flex-col gap-3.5">
        <TopBar
          activeView={activeView}
          exportMode={exportMode}
          onChangeExportMode={setExportMode}
          theme={theme}
          onToggleTheme={toggleTheme}
          glassTint={glassTint}
          onChangeGlassTint={setGlassTint}
          onBackToLibrary={() => {
            setSelectedReviewTrackId(null);
            setSelectedDuplicateGroupKey(null);
            setActiveView("library");
          }}
        />

        {!depsBannerDismissed && !isWelcomeDepsOpen && (
          <DependencyBanner
            status={depsStatus}
            progress={depsProgress}
            isInstalling={Boolean(
              installingTools.ffmpeg || installingTools["yt-dlp"],
            )}
            onAutoInstall={() => void handleInstallMissingDependencies()}
            onDismiss={() => setDepsBannerDismissed(true)}
          />
        )}

        {library.errorMessage && (
          <div className="modal-surface text-semantic-danger flex shrink-0 items-center justify-between gap-3 rounded-[16px] border-rose-500/35 px-4 py-2.5 text-[12.5px] font-medium">
            <span className="flex items-center gap-2">
              <AlertCircle className="h-4 w-4 shrink-0" />
              <span>{library.errorMessage}</span>
            </span>
            <button
              type="button"
              onClick={library.clearError}
              aria-label="Fermer l'alerte"
              className="cursor-pointer rounded-full p-1 hover:bg-black/10 dark:hover:bg-white/10"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          </div>
        )}

        {activeView === "playlists" && playlistsState.error && (
          <div className="modal-surface text-semantic-danger flex shrink-0 items-center justify-between gap-3 rounded-[16px] border-rose-500/35 px-4 py-2.5 text-[12.5px] font-medium">
            <span className="flex items-center gap-2">
              <AlertCircle className="h-4 w-4 shrink-0" />
              <span>{playlistsState.error}</span>
            </span>
            <button
              type="button"
              onClick={playlistsState.clearError}
              aria-label="Fermer l'alerte playlist"
              className="cursor-pointer rounded-full p-1 hover:bg-black/10 dark:hover:bg-white/10"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          </div>
        )}

        {activeView === "library" && (
          <>
            {library.tracks.length === 0 ? (
              <DropZoneCard
                onPickFolder={() => void library.pickFolder()}
                onPickFiles={() => void library.pickFiles()}
                isScanning={library.isScanning}
              />
            ) : (
              <>
                <TrackQueueList
                  tracks={library.tracks}
                  duplicateGroupByTrackId={library.duplicateGroupByTrackId}
                  onOpenDuplicates={openDuplicateComparator}
                  onRemoveTrack={library.removeTrack}
                  onLookupTrack={handleLookupTrack}
                  onOpenReviewTrack={openTrackInReview}
                  onRevealExportedFile={handleRevealExportedFile}
                  onClearAll={library.clearTracks}
                  onPickFolder={() => void library.pickFolder()}
                  onPickFiles={() => void library.pickFiles()}
                  isScanning={library.isScanning}
                  isRunningBatch={library.isRunningBatch}
                  batchAction={library.batchAction}
                  isResumedSession={library.isResumedSession}
                  keyFormat={keyFormat}
                  proDjMode={proDjMode}
                  playlists={playlistsState.playlists}
                  onAddTracksToPlaylist={(playlistId, tracks) =>
                    void handleAddTracksToPlaylist(playlistId, tracks)
                  }
                  onCreatePlaylistAndAddTracks={(name, tracks) =>
                    void handleCreatePlaylistAndAddTracks(name, tracks)
                  }
                />

                <FloatingActionDock
                  queueStats={library.queueStats}
                  protectedCount={library.protectedCount}
                  totalSizeLabel={library.totalSizeLabel}
                  exportMode={exportMode}
                  hardwareProfile={hardwareProfile}
                  notice={library.notice}
                  isRunningBatch={library.isRunningBatch}
                  batchAction={library.batchAction}
                  batchProgress={library.batchProgress}
                  onRunLookup={() => void library.startBatchLookup()}
                  onStopLookup={() => void library.stopBatchLookup()}
                  onRunBatch={() => void handleRunBatchExport()}
                  onForceRunBatch={() =>
                    void handleRunBatchExport({ forceAll: true })
                  }
                  onSelectHardwareProfile={setHardwareProfile}
                  onOpenSettings={() => setActiveView("settings")}
                />
              </>
            )}
          </>
        )}

        {activeView === "playlists" && (
          <PlaylistsView
            playlists={playlistsState.playlists}
            selectedPlaylistId={playlistsState.selectedPlaylistId}
            onSelectPlaylist={playlistsState.setSelectedPlaylistId}
            onCreatePlaylist={async (name) => {
              const created = await playlistsState.createPlaylist(name);
              if (created) showToast(`Playlist « ${created.name} » créée`);
              return created;
            }}
            onRenamePlaylist={async (id, name) => {
              const updated = await playlistsState.renamePlaylist(id, name);
              if (updated) showToast(`Playlist renommée en « ${updated.name} »`);
              return updated;
            }}
            onUpdatePlaylistDetails={async (id, name, description) => {
              const updated = await playlistsState.updatePlaylistDetails(
                id,
                name,
                description,
              );
              if (updated) showToast(`Playlist « ${updated.name} » mise à jour`);
              return updated;
            }}
            onSetPlaylistCover={async (id, sourceImagePath) => {
              const updated = await playlistsState.setPlaylistCover(
                id,
                sourceImagePath,
              );
              if (updated) showToast("Photo de couverture enregistrée");
              return updated;
            }}
            onClearPlaylistCover={async (id) => {
              const updated = await playlistsState.clearPlaylistCover(id);
              if (updated) showToast("Pochette automatique restaurée");
              return updated;
            }}
            onDeletePlaylist={async (id) => {
              const ok = await playlistsState.deletePlaylist(id);
              if (ok) showToast("Playlist supprimée");
              return ok;
            }}
            onReorderPlaylists={playlistsState.reorderPlaylists}
            onRemoveTrack={playlistsState.removeTrackFromPlaylist}
            onReorderTracks={playlistsState.reorderPlaylistTracks}
            onTransferTrack={async (src, dst, entryId, copy) => {
              const ok = await playlistsState.transferTrack(
                src,
                dst,
                entryId,
                copy,
              );
              if (ok) {
                const targetName =
                  playlistsState.playlists.find((p) => p.id === dst)?.name ??
                  "la playlist";
                showToast(
                  `Piste ${copy ? "copiée" : "déplacée"} vers « ${targetName} »`,
                );
              }
              return ok;
            }}
            onCreateAndTransferTrack={handleCreateAndTransferTrack}
            onExportM3u8={handleExportPlaylistM3u8}
            onCreateAiPlaylist={async (name, description, tracks) => {
              const created = await playlistsState.createPlaylist(
                name,
                description,
              );
              if (!created) return false;
              const added = await playlistsState.addTracksToPlaylist(
                created.id,
                tracks,
              );
              playlistsState.setSelectedPlaylistId(created.id);
              const count = added?.addedCount ?? tracks.length;
              showToast(
                `Playlist IA « ${created.name} » créée (${count} piste${count > 1 ? "s" : ""})`,
              );
              return true;
            }}
            libraryTracks={library.tracks}
            isExporting={playlistsState.isExporting}
            proDjMode={proDjMode}
            keyFormat={keyFormat}
            onGoToLibrary={() => setActiveView("library")}
            onOpenSettings={() => setActiveView("settings")}
          />
        )}

        {activeView === "review" && (
          <ReviewQueueView
            reviewTracks={editorTracks}
            selectedTrackId={selectedReviewTrackId}
            onSelectTrack={setSelectedReviewTrackId}
            exportMode={exportMode}
            formatMode={formatMode}
            hardwareProfile={hardwareProfile}
            normalizationMode={normalizationMode}
            keyFormat={keyFormat}
            proDjMode={proDjMode}
            exportDir={customExportDir}
            onTrackValidated={handleTrackValidatedFromReview}
            onTrackResolved={handleTrackResolvedFromReview}
            onBackToLibrary={() => {
              setSelectedReviewTrackId(null);
              setActiveView("library");
            }}
          />
        )}

        {activeView === "duplicates" && (
          <DuplicateComparatorView
            groups={library.duplicateGroups}
            tracks={library.tracks}
            selectedGroupKey={selectedDuplicateGroupKey}
            dismissedPairs={library.dismissedDuplicatePairs}
            onSelectGroup={setSelectedDuplicateGroupKey}
            onKeepTrack={handleKeepDuplicateTrack}
            onKeepBoth={handleKeepBothDuplicates}
            onDeleteBoth={handleDeleteBothDuplicates}
            onKeepSelected={handleKeepSelectedDuplicates}
            onKeepAll={handleKeepAllDuplicates}
            onDeleteAll={handleDeleteAllDuplicates}
            onBackToLibrary={() => {
              setSelectedDuplicateGroupKey(null);
              setActiveView("library");
            }}
          />
        )}

        {activeView === "settings" && (
          <SettingsView
            theme={theme}
            onSelectTheme={setTheme}
            glassTint={glassTint}
            onSelectGlassTint={setGlassTint}
            proDjMode={proDjMode}
            onToggleProDjMode={setProDjMode}
            exportMode={exportMode}
            onSelectExportMode={setExportMode}
            exportDirPath={activeExportDir}
            isCustomExportDir={customExportDir !== null}
            onPickExportDir={() => void handlePickExportDir()}
            onResetExportDir={handleResetExportDir}
            onOpenExportFolder={() => void library.openExportFolder()}
            formatMode={formatMode}
            onSelectFormatMode={setFormatMode}
            hardwareProfile={hardwareProfile}
            onSelectHardwareProfile={setHardwareProfile}
            normalizationMode={normalizationMode}
            onSelectNormalizationMode={setNormalizationMode}
            keyFormat={keyFormat}
            onSelectKeyFormat={setKeyFormat}
            depsStatus={depsStatus}
            depsUpdates={depsUpdates}
            isCheckingDepsUpdates={isCheckingDepsUpdates}
            depsProgress={depsProgress}
            installingTools={installingTools}
            depsError={depsError}
            onInstallDependency={(tool) => void handleInstallDependency(tool)}
            onCheckDepsUpdates={() => void refreshDependencyUpdates()}
            onRemoveManagedDependency={(tool) =>
              void handleRemoveManagedDependency(tool)
            }
            mcpStatus={mcpStatus}
            isTogglingMcp={isTogglingMcp}
            mcpError={mcpError}
            onToggleMcpServer={(enable) => void handleToggleMcpServer(enable)}
            onDisconnectMcpClient={(sessionId) =>
              void handleDisconnectMcpClient(sessionId)
            }
            onCopyMcpConfig={handleCopyMcpConfig}
            libraryTrackCount={library.tracks.length}
            onExportLibraryIndex={handleExportLibraryIndex}
            appVersion={health?.version ?? "0.6.0"}
          />
        )}
      </main>

      {/* Welcome Essential Components Modal (First Launch, Non-Blocking) */}
      <WelcomeDepsModal
        open={isWelcomeDepsOpen}
        status={depsStatus}
        progress={depsProgress}
        installingTools={installingTools}
        errorMessage={depsError}
        onInstallAll={() => void handleInstallMissingDependencies()}
        onDismissLater={handleDismissWelcomeDepsLater}
      />

      {/* Session Resume Modal (#13) */}
      <SessionResumeModal
        summary={library.pendingSessionSummary}
        onResume={() => void handleResumeSession()}
        onStartFresh={() => void handleStartNewSession()}
      />

      {/* Network Resilience 3-Choice Modal (#13) */}
      <NetworkResilienceModal
        interruption={library.networkInterruption}
        onRetry={() => void handleRetryInterruptedBatch()}
        onExportReady={() => void handleExportReadyFromInterruption()}
        onSaveAndQuit={() => void library.quitAfterSaving()}
        onDismiss={library.dismissNetworkInterruption}
      />

      <ToastNotification
        toast={toast}
        onClose={() => setToast(null)}
        hasBottomDock={activeView === "library" && library.tracks.length > 0}
      />
    </GlassShell>
  );
}
