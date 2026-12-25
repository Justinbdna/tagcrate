import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { getLanguage, localizeBackendMessage, t, tp } from "../i18n";
import { useI18n, useOnLanguageChange } from "./useI18n";
import {
  checkAlbumConsistency,
  clearEmbeddedArtworkCache,
  clearSessionCache,
  detectDuplicateGroups,
  exitApp,
  extractEmbeddedArtworks,
  getSessionCacheSummary,
  isTauriEnvironment,
  loadSessionCache,
  lookupTrackMetadata,
  openAudioFilesDialog,
  openExportDirectory,
  openFolderDialog,
  removeEmbeddedArtworkFiles,
  revealInFileManager,
  runBatchLookup,
  cancelBatchLookup,
  runBatchPipeline,
  saveSessionCache,
  scanAudioPaths,
  subscribeToPipelineProgress,
  subscribeToPipelineProgressBatch,
  subscribeToTrackArtworks,
  subscribeToWindowDragDrop,
} from "../services/tauriBridge";
import type {
  AlbumConsistencyReport,
  AudioNormalizationMode,
  AudioTrackItem,
  BatchSummary,
  BatchTrackInput,
  DuplicateGroup,
  ExportFormatMode,
  ExportMode,
  HardwareProfile,
  KeyFormat,
  ManualExportResult,
  NetworkInterruptionState,
  PipelineProgressEvent,
  QueueStats,
  SessionCache,
  SessionCacheSummary,
  TrackMetadata,
} from "../types/track";
import { formatFileSize } from "../utils/format";

const PROTECTED_KEYWORDS = [
  "live",
  "acoustic",
  "sped up",
  "slowed",
  "reverb",
  "nightcore",
  "chopped",
  "instrumental",
  "remix",
  "mashup",
];

const SUPPORTED_EXT_SET = new Set(["MP3", "M4A", "AAC", "FLAC", "WAV"]);
const BROWSER_CACHE_KEY = "tagcrate_session_cache_v1";

export function makeDuplicatePairKey(idA: string, idB: string): string {
  return idA < idB ? `${idA}|||${idB}` : `${idB}|||${idA}`;
}

function normalizeForDupFallback(raw: string): string {
  return raw
    .normalize("NFD")
    .replace(/[\u0300-\u036f]/g, "")
    .toLowerCase()
    .replace(/['’‘`]/g, "")
    .replace(/[^a-z0-9]+/g, " ")
    .trim();
}

function cleanStemFallback(fileName: string): string {
  const stem = fileName.normalize("NFC").replace(/\.[^.]+$/, "");
  return stem
    .replace(/^\s*\d{1,3}\s*[-._–—)\]]\s*/, "")
    .replace(/\s*(?:[-–—]\s*)?(?:copy|copie)(?:\s*\d{1,2})?\s*$/i, "")
    .replace(/\s*\(\d{1,2}\)\s*$/, "")
    .replace(/__+mac(?:\s*\d{1,2})?\s*$/i, "")
    .replace(/__+\d{1,2}\s*$/, "")
    .replace(/_(\d{1,2})\s*$/, "")
    .replace(/_/g, " ")
    .replace(/\s+/g, " ")
    .trim();
}

function detectDuplicatesBrowserFallback(
  tracks: AudioTrackItem[],
): DuplicateGroup[] {
  const buckets = new Map<
    string,
    { label: string; reason: string; items: AudioTrackItem[] }
  >();

  for (const track of tracks) {
    let key: string;
    let label: string;
    let reason: string;

    if (track.metadata) {
      const normArtist = normalizeForDupFallback(track.metadata.artist);
      const cleanTitle = track.metadata.title
        .replace(/\s*[([]\s*(?:feat\.?|ft\.?|featuring)\s+[^)\]]+[)\]]?/gi, "")
        .trim();
      const normTitle = normalizeForDupFallback(cleanTitle);
      key = `at::${normArtist}::${normTitle}`;
      label = `${track.metadata.artist} — ${cleanTitle}`;
      reason = t("library.dupReasonMeta");
    } else {
      const cleaned = cleanStemFallback(track.fileName);
      const norm = normalizeForDupFallback(cleaned);
      if (!norm) continue;
      key = `stem::${norm}`;
      label = cleaned;
      reason = t("library.dupReasonStem");
    }

    const existing = buckets.get(key);
    if (existing) {
      existing.items.push(track);
    } else {
      buckets.set(key, { label, reason, items: [track] });
    }
  }

  const groups: DuplicateGroup[] = [];
  for (const [groupKey, bucket] of buckets.entries()) {
    if (bucket.items.length < 2) continue;
    groups.push({
      groupKey,
      displayLabel: bucket.label,
      matchReason: bucket.reason,
      trackIds: bucket.items.map((t) => t.id),
    });
  }
  return groups;
}

function buildBrowserTrack(file: File): AudioTrackItem | null {
  const dotIdx = file.name.lastIndexOf(".");
  if (dotIdx === -1) return null;
  const ext = file.name.slice(dotIdx + 1).toUpperCase();
  if (!SUPPORTED_EXT_SET.has(ext)) return null;

  const lower = file.name.toLowerCase();
  const relPath =
    (file as File & { webkitRelativePath?: string }).webkitRelativePath ||
    file.name;
  const parts = relPath.split("/");
  const parentFolder =
    parts.length > 1 ? parts[parts.length - 2] : t("library.browserImportFolder");

  return {
    id: `${relPath.toLowerCase()}::${file.size}`,
    sourcePath: relPath,
    fileName: file.name,
    parentFolder,
    extension: ext,
    sizeBytes: file.size,
    hasProtectedKeyword: PROTECTED_KEYWORDS.some((kw) => lower.includes(kw)),
    status: "pending",
  };
}

function summarizeBrowserSession(session: SessionCache): SessionCacheSummary {
  let exportedCount = 0;
  let identifiedCount = 0;
  let needsReviewCount = 0;

  for (const track of session.tracks) {
    if (track.status === "completed" && track.exportedPath) {
      exportedCount += 1;
    } else if (track.status === "completed") {
      identifiedCount += 1;
    } else if (track.status === "needs_review" || track.status === "failed") {
      needsReviewCount += 1;
    }
  }

  const totalTracks = session.tracks.length;
  const remainingCount = Math.max(0, totalTracks - exportedCount);

  return {
    hasSession: totalTracks > 0,
    isUnfinished: totalTracks > 0 && remainingCount > 0,
    updatedAtMs: session.updatedAtMs,
    exportMode: session.exportMode,
    totalTracks,
    exportedCount,
    identifiedCount,
    needsReviewCount,
    remainingCount,
    cacheFilePath: "localStorage (preview)",
  };
}

export function useTrackLibrary(
  exportMode: ExportMode,
  onRestoreExportMode: (mode: ExportMode) => void,
  formatMode: ExportFormatMode = "passthrough",
  hardwareProfile: HardwareProfile = "standard",
  customExportDir: string | null = null,
  onRestoreExportDir?: (dir: string | null) => void,
  normalizationMode: AudioNormalizationMode = "off",
  keyFormat: KeyFormat = "camelot",
) {
  const { language } = useI18n();
  const [tracks, setTracks] = useState<AudioTrackItem[]>([]);
  const [isScanning, setIsScanning] = useState(false);
  const [batchAction, setBatchAction] = useState<"lookup" | "export" | null>(
    null,
  );
  const isRunningBatch = batchAction !== null;
  const [isDraggingOver, setIsDraggingOver] = useState(false);
  const [batchProgress, setBatchProgress] =
    useState<PipelineProgressEvent | null>(null);
  const [noticeState, setNoticeState] = useState<{ render: () => string } | null>(null);
  const setNotice = useCallback((render: (() => string) | null) => {
    setNoticeState(render ? { render } : null);
  }, []);
  // Le message est reconstruit à chaque changement de langue (jamais figé en FR/EN).
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const notice = useMemo(() => (noticeState ? noticeState.render() : null), [noticeState, language]);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);
  useOnLanguageChange(() => setErrorMessage(null));
  // Signature du dernier export par piste (`mode|profil|format|norm|key|dir`)
  // pour débloquer instantanément le ré-export dès qu'on change de profil ou format.
  const [exportedSignatures, setExportedSignatures] = useState<
    Record<string, string>
  >({});

  const currentExportSignature = useMemo(
    () =>
      [
        exportMode,
        hardwareProfile,
        formatMode,
        normalizationMode,
        keyFormat,
        customExportDir ?? "",
      ].join("|"),
    [
      exportMode,
      hardwareProfile,
      formatMode,
      normalizationMode,
      keyFormat,
      customExportDir,
    ],
  );
  const currentExportSignatureRef = useRef(currentExportSignature);
  currentExportSignatureRef.current = currentExportSignature;
  const exportedSignaturesRef = useRef(exportedSignatures);
  exportedSignaturesRef.current = exportedSignatures;

  // Sprint 2 Bloc 3 — Session persistence (#13)
  const [pendingSessionSummary, setPendingSessionSummary] =
    useState<SessionCacheSummary | null>(null);
  const [isResumedSession, setIsResumedSession] = useState(false);
  const sessionReadyRef = useRef(false);
  const tracksRef = useRef<AudioTrackItem[]>(tracks);
  tracksRef.current = tracks;
  const exportModeRef = useRef<ExportMode>(exportMode);
  exportModeRef.current = exportMode;
  const formatModeRef = useRef<ExportFormatMode>(formatMode);
  formatModeRef.current = formatMode;
  const hardwareProfileRef = useRef<HardwareProfile>(hardwareProfile);
  hardwareProfileRef.current = hardwareProfile;
  const normalizationModeRef = useRef<AudioNormalizationMode>(normalizationMode);
  normalizationModeRef.current = normalizationMode;
  const keyFormatRef = useRef<KeyFormat>(keyFormat);
  keyFormatRef.current = keyFormat;
  const customExportDirRef = useRef<string | null>(customExportDir);
  customExportDirRef.current = customExportDir;
  const batchActionRef = useRef<"lookup" | "export" | null>(batchAction);
  batchActionRef.current = batchAction;
  const stopRequestedRef = useRef(false);
  const isPersistingRef = useRef(false);
  const pendingPersistRef = useRef<{
    tracks: AudioTrackItem[];
    mode: ExportMode;
  } | null>(null);
  const batchFlushTimerRef = useRef<number | null>(null);
  const artworkGenerationRef = useRef(0);

  // Sprint 2 Bloc 3 — Network resilience modal (#13)
  const [networkInterruption, setNetworkInterruption] =
    useState<NetworkInterruptionState | null>(null);

  // Sprint 2 Bloc 3 — Duplicate detection (#14)
  const [rawDuplicateGroups, setRawDuplicateGroups] = useState<
    DuplicateGroup[]
  >([]);
  const [dismissedDuplicatePairs, setDismissedDuplicatePairs] = useState<
    Set<string>
  >(() => new Set());

  // v0.6.2 Lot 1 (#86) — Contrôle pré-export de cohérence par album (anti-fragmentation iOS)
  const [albumConsistencyReport, setAlbumConsistencyReport] =
    useState<AlbumConsistencyReport>({
      totalAlbumsChecked: 0,
      issues: [],
      hasIssues: false,
    });

  const browserFileInputRef = useRef<HTMLInputElement | null>(null);
  const browserFolderInputRef = useRef<HTMLInputElement | null>(null);

  const persistSessionNow = useCallback(
    async (tracksToSave: AudioTrackItem[], modeToSave: ExportMode) => {
      if (batchFlushTimerRef.current !== null) {
        window.clearTimeout(batchFlushTimerRef.current);
        batchFlushTimerRef.current = null;
      }

      if (isPersistingRef.current) {
        pendingPersistRef.current = {
          tracks: tracksToSave,
          mode: modeToSave,
        };
        return;
      }

      isPersistingRef.current = true;
      let nextBatch: { tracks: AudioTrackItem[]; mode: ExportMode } | null = {
        tracks: tracksToSave,
        mode: modeToSave,
      };

      try {
        while (nextBatch) {
          const current = nextBatch;
          nextBatch = null;
          const payload: SessionCache = {
            version: 1,
            updatedAtMs: Date.now(),
            exportMode: current.mode,
            exportDir: customExportDirRef.current ?? undefined,
            tracks: current.tracks,
          };

          if (isTauriEnvironment()) {
            try {
              if (current.tracks.length === 0) {
                await clearSessionCache();
              } else {
                await saveSessionCache(payload);
              }
            } catch {
              // Non-blocking persistence failure
            }
          } else {
            try {
              if (current.tracks.length === 0) {
                window.localStorage.removeItem(BROWSER_CACHE_KEY);
              } else {
                window.localStorage.setItem(
                  BROWSER_CACHE_KEY,
                  JSON.stringify(payload),
                );
              }
            } catch {
              // Ignore storage quota errors in browser preview
            }
          }

          if (pendingPersistRef.current) {
            nextBatch = pendingPersistRef.current;
            pendingPersistRef.current = null;
          }
        }
      } finally {
        isPersistingRef.current = false;
      }
    },
    [],
  );

  const scheduleBatchPersist = useCallback(() => {
    if (!sessionReadyRef.current || batchFlushTimerRef.current !== null) return;
    batchFlushTimerRef.current = window.setTimeout(() => {
      batchFlushTimerRef.current = null;
      if (sessionReadyRef.current) {
        void persistSessionNow(tracksRef.current, exportModeRef.current);
      }
    }, 1200);
  }, [persistSessionNow]);

  // Check for an unfinished saved session on startup
  useEffect(() => {
    let active = true;

    async function checkSavedSession() {
      if (isTauriEnvironment()) {
        try {
          const summary = await getSessionCacheSummary();
          if (!active) return;
          if (summary.hasSession && summary.isUnfinished) {
            setPendingSessionSummary(summary);
          } else {
            sessionReadyRef.current = true;
          }
        } catch {
          if (active) sessionReadyRef.current = true;
        }
      } else {
        try {
          const raw = window.localStorage.getItem(BROWSER_CACHE_KEY);
          if (raw) {
            const parsed = JSON.parse(raw) as SessionCache;
            const summary = summarizeBrowserSession(parsed);
            if (active && summary.hasSession && summary.isUnfinished) {
              setPendingSessionSummary(summary);
              return;
            }
          }
        } catch {
          // Ignore invalid preview storage
        }
        if (active) sessionReadyRef.current = true;
      }
    }

    void checkSavedSession();
    return () => {
      active = false;
    };
  }, []);

  // Auto-save cache.json whenever tracks or exportMode change outside active batches
  useEffect(() => {
    if (!sessionReadyRef.current || isRunningBatch) return;
    const timer = window.setTimeout(() => {
      void persistSessionNow(tracks, exportMode);
    }, 220);
    return () => window.clearTimeout(timer);
  }, [tracks, exportMode, isRunningBatch, persistSessionNow]);

  // Guaranteed flush of cache.json when closing the window
  useEffect(() => {
    const handleBeforeUnload = () => {
      if (sessionReadyRef.current && tracksRef.current.length > 0) {
        void persistSessionNow(tracksRef.current, exportModeRef.current);
      }
    };
    window.addEventListener("beforeunload", handleBeforeUnload);
    return () => {
      window.removeEventListener("beforeunload", handleBeforeUnload);
      if (batchFlushTimerRef.current !== null) {
        window.clearTimeout(batchFlushTimerRef.current);
        batchFlushTimerRef.current = null;
      }
    };
  }, [persistSessionNow]);

  const queueArtworkExtraction = useCallback((items: AudioTrackItem[]) => {
    if (!isTauriEnvironment() || items.length === 0) return;
    const payload = items
      .filter(
        (item) =>
          !item.embeddedArtworkPath &&
          !item.localArtworkPath &&
          !item.metadata?.artworkUrl,
      )
      .map((item) => ({ id: item.id, sourcePath: item.sourcePath }));
    if (payload.length > 0) {
      void extractEmbeddedArtworks(payload);
    }
  }, []);

  const resumePreviousSession = useCallback(async (): Promise<boolean> => {
    try {
      let restored: SessionCache | null = null;
      if (isTauriEnvironment()) {
        restored = await loadSessionCache();
      } else {
        const raw = window.localStorage.getItem(BROWSER_CACHE_KEY);
        if (raw) restored = JSON.parse(raw) as SessionCache;
      }

      if (restored && restored.tracks.length > 0) {
        onRestoreExportMode(restored.exportMode);
        if (restored.exportDir && onRestoreExportDir) {
          onRestoreExportDir(restored.exportDir);
        }
        setTracks(restored.tracks);
        queueArtworkExtraction(restored.tracks);
        setIsResumedSession(true);
        const exported = restored.tracks.filter(
          (t) => t.status === "completed" && Boolean(t.exportedPath),
        ).length;
        const remaining = restored.tracks.length - exported;
        setNotice(() => 
          t("library.sessionResumedNotice", {
            exported: tp(
              "library.alreadyProcessed.one",
              "library.alreadyProcessed.other",
              exported,
            ),
            remaining: tp(
              "library.remainingCount.one",
              "library.remainingCount.other",
              remaining,
            ),
          }),
        );
      }
      setPendingSessionSummary(null);
      sessionReadyRef.current = true;
      return Boolean(restored && restored.tracks.length > 0);
    } catch (err) {
      setErrorMessage(
        err instanceof Error ? err.message : t("library.loadSessionError"),
      );
      setPendingSessionSummary(null);
      sessionReadyRef.current = true;
      return false;
    }
  }, [onRestoreExportDir, onRestoreExportMode, queueArtworkExtraction]);

  const startNewSession = useCallback(async () => {
    artworkGenerationRef.current += 1;
    setPendingSessionSummary(null);
    setIsResumedSession(false);
    setTracks([]);
    tracksRef.current = [];
    setExportedSignatures({});
    setDismissedDuplicatePairs(new Set());
    sessionReadyRef.current = true;
    await Promise.all([
      persistSessionNow([], exportModeRef.current),
      clearEmbeddedArtworkCache().catch(() => 0),
    ]);
  }, [persistSessionNow]);

  // Duplicate detection whenever tracks change (skipped during active batches + debounced for 3,000+ tracks)
  const duplicateSignatureKey = useMemo(
    () =>
      tracks
        .map(
          (t) =>
            `${t.id}|${t.fileName}|${t.extension}|${t.sizeBytes}|${t.bitrateKbps ?? ""}|${t.metadata?.artist ?? ""}|${t.metadata?.title ?? ""}`,
        )
        .join("\n"),
    [tracks],
  );

  useEffect(() => {
    let active = true;
    if (isRunningBatch) {
      return;
    }
    if (tracks.length < 2) {
      setRawDuplicateGroups([]);
      return;
    }

    const timer = window.setTimeout(() => {
      const snapshot = tracksRef.current;
      if (isTauriEnvironment()) {
        detectDuplicateGroups(snapshot)
          .then((groups) => {
            if (active) setRawDuplicateGroups(groups);
          })
          .catch(() => {
            if (active) {
              setRawDuplicateGroups(detectDuplicatesBrowserFallback(snapshot));
            }
          });
      } else {
        setRawDuplicateGroups(detectDuplicatesBrowserFallback(snapshot));
      }
    }, 320);

    return () => {
      active = false;
      window.clearTimeout(timer);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [duplicateSignatureKey, isRunningBatch]);

  // Pre-export album consistency check (#86 — detects albumArtist / album / genre divergences)
  const albumConsistencySignatureKey = useMemo(
    () =>
      tracks
        .filter((t) => Boolean(t.metadata))
        .map(
          (t) =>
            `${t.id}|${t.metadata?.album ?? ""}|${t.metadata?.albumArtist ?? ""}|${t.metadata?.genre ?? ""}`,
        )
        .join("\n"),
    [tracks],
  );

  useEffect(() => {
    let active = true;
    if (isRunningBatch) return;

    const withMeta = tracksRef.current.filter((t) => Boolean(t.metadata));
    if (withMeta.length < 2) {
      setAlbumConsistencyReport({
        totalAlbumsChecked: 0,
        issues: [],
        hasIssues: false,
      });
      return;
    }

    const timer = window.setTimeout(() => {
      if (isTauriEnvironment()) {
        checkAlbumConsistency(tracksRef.current)
          .then((report) => {
            if (active) setAlbumConsistencyReport(report);
          })
          .catch(() => {
            // Non-blocking audit
          });
      }
    }, 320);

    return () => {
      active = false;
      window.clearTimeout(timer);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [albumConsistencySignatureKey, isRunningBatch]);

  const harmonizeAlbumConsistency = useCallback((): number => {
    const issues = albumConsistencyReport.issues;
    if (issues.length === 0) return 0;

    setTracks((prev) => {
      const updatesByTrackId = new Map<
        string,
        Partial<Pick<TrackMetadata, "albumArtist" | "album" | "genre">>
      >();

      for (const issue of issues) {
        for (const tid of issue.affectedTrackIds) {
          const patch = updatesByTrackId.get(tid) ?? {};
          if (issue.field === "album_artist") {
            patch.albumArtist = issue.recommendedValue;
          } else if (issue.field === "album") {
            patch.album = issue.recommendedValue;
          } else if (issue.field === "genre") {
            patch.genre = issue.recommendedValue;
          }
          updatesByTrackId.set(tid, patch);
        }
      }

      return prev.map((track) => {
        const patch = updatesByTrackId.get(track.id);
        if (!patch || !track.metadata) return track;
        return {
          ...track,
          exportedPath: undefined,
          metadata: {
            ...track.metadata,
            ...patch,
          },
        };
      });
    });

    setAlbumConsistencyReport((prev) => ({
      ...prev,
      issues: [],
      hasIssues: false,
    }));
    return issues.length;
  }, [albumConsistencyReport.issues]);

  // Filter out groups where every pair has been explicitly dismissed ("Garder les deux")
  const duplicateGroups = useMemo<DuplicateGroup[]>(() => {
    const existingIds = new Set(tracks.map((t) => t.id));
    return rawDuplicateGroups
      .map((group) => ({
        ...group,
        trackIds: group.trackIds.filter((id) => existingIds.has(id)),
      }))
      .filter((group) => {
        if (group.trackIds.length < 2) return false;
        for (let i = 0; i < group.trackIds.length; i += 1) {
          for (let j = i + 1; j < group.trackIds.length; j += 1) {
            const pairKey = makeDuplicatePairKey(
              group.trackIds[i],
              group.trackIds[j],
            );
            if (!dismissedDuplicatePairs.has(pairKey)) {
              return true;
            }
          }
        }
        return false;
      });
  }, [rawDuplicateGroups, tracks, dismissedDuplicatePairs]);

  const duplicateGroupByTrackId = useMemo(() => {
    const map = new Map<string, DuplicateGroup>();
    for (const group of duplicateGroups) {
      for (const id of group.trackIds) {
        map.set(id, group);
      }
    }
    return map;
  }, [duplicateGroups]);

  const dismissDuplicatePair = useCallback((idA: string, idB: string) => {
    const key = makeDuplicatePairKey(idA, idB);
    setDismissedDuplicatePairs((prev) => {
      const next = new Set(prev);
      next.add(key);
      return next;
    });
  }, []);

  const dismissDuplicateGroup = useCallback((trackIds: string[]) => {
    if (trackIds.length < 2) return;
    setDismissedDuplicatePairs((prev) => {
      const next = new Set(prev);
      for (let i = 0; i < trackIds.length; i += 1) {
        for (let j = i + 1; j < trackIds.length; j += 1) {
          next.add(makeDuplicatePairKey(trackIds[i], trackIds[j]));
        }
      }
      return next;
    });
  }, []);

  const mergeTracks = useCallback(
    (incoming: AudioTrackItem[], skippedCount: number) => {
      let addedCount = 0;
      let duplicateCount = 0;

      // User dropped files directly while resume modal wasn't dismissed -> activate session
      if (!sessionReadyRef.current) {
        setPendingSessionSummary(null);
        sessionReadyRef.current = true;
      }

      setTracks((prev) => {
        const existingIds = new Set(prev.map((item) => item.id));
        const next = [...prev];

        for (const item of incoming) {
          if (existingIds.has(item.id)) {
            duplicateCount += 1;
          } else {
            existingIds.add(item.id);
            next.push(item);
            addedCount += 1;
          }
        }
        return next;
      });

      if (addedCount > 0) {
        setBatchProgress(null);
      }

      if (addedCount === 0 && incoming.length === 0) {
        setNotice(() => 
          skippedCount > 0
            ? tp(
                "library.noAudioFoundWithSkipped.one",
                "library.noAudioFoundWithSkipped.other",
                skippedCount,
              )
            : t("library.noAudioFound"),
        );
        return;
      }

      const segments: Array<() => string> = [];
      if (addedCount > 0) {
        segments.push(
          () => tp("library.addedTracks.one", "library.addedTracks.other", addedCount),
        );
      }
      if (duplicateCount > 0) {
        segments.push(
          () => tp(
            "library.alreadyPresent.one",
            "library.alreadyPresent.other",
            duplicateCount,
          ),
        );
      }
      if (skippedCount > 0) {
        segments.push(
          () => tp(
            "library.nonAudioSkipped.one",
            "library.nonAudioSkipped.other",
            skippedCount,
          ),
        );
      }
      setNotice(() => segments.map((part) => part()).join(" · "));
    },
    [],
  );

  const importNativePaths = useCallback(
    async (paths: string[]) => {
      if (paths.length === 0) return;
      setErrorMessage(null);
      setIsScanning(true);
      try {
        const result = await scanAudioPaths(paths);
        mergeTracks(result.tracks, result.skippedCount);
        queueArtworkExtraction(result.tracks);
      } catch (err) {
        setErrorMessage(
          err instanceof Error ? err.message : t("library.scanError"),
        );
      } finally {
        setIsScanning(false);
      }
    },
    [mergeTracks, queueArtworkExtraction],
  );

  const importBrowserFiles = useCallback(
    (files: FileList | File[]) => {
      setErrorMessage(null);
      const list = Array.from(files);
      if (list.length === 0) return;

      const parsed: AudioTrackItem[] = [];
      let skipped = 0;

      for (const file of list) {
        const track = buildBrowserTrack(file);
        if (track) {
          parsed.push(track);
        } else {
          skipped += 1;
        }
      }

      mergeTracks(parsed, skipped);
    },
    [mergeTracks],
  );

  const pickFolder = useCallback(async () => {
    setErrorMessage(null);
    if (!isTauriEnvironment()) {
      browserFolderInputRef.current?.click();
      return;
    }

    try {
      const selected = await openFolderDialog();
      if (selected.length > 0) {
        await importNativePaths(selected);
      }
    } catch (err) {
      setErrorMessage(
        err instanceof Error ? err.message : t("library.folderDialogError"),
      );
    }
  }, [importNativePaths]);

  const pickFiles = useCallback(async () => {
    setErrorMessage(null);
    if (!isTauriEnvironment()) {
      browserFileInputRef.current?.click();
      return;
    }

    try {
      const selected = await openAudioFilesDialog();
      if (selected.length > 0) {
        await importNativePaths(selected);
      }
    } catch (err) {
      setErrorMessage(
        err instanceof Error ? err.message : t("library.filesDialogError"),
      );
    }
  }, [importNativePaths]);

  const removeTrack = useCallback((id: string) => {
    const removedThumb = tracksRef.current.find(
      (item) => item.id === id,
    )?.embeddedArtworkPath;
    setTracks((prev) => prev.filter((item) => item.id !== id));
    if (removedThumb) {
      void removeEmbeddedArtworkFiles([removedThumb]).catch(() => 0);
    }
  }, []);

  const removeTracks = useCallback((ids: string[]) => {
    if (ids.length === 0) return;
    const dropSet = new Set(ids);
    const removedThumbs = tracksRef.current
      .filter((item) => dropSet.has(item.id) && Boolean(item.embeddedArtworkPath))
      .map((item) => item.embeddedArtworkPath as string);
    setTracks((prev) => prev.filter((item) => !dropSet.has(item.id)));
    if (removedThumbs.length > 0) {
      void removeEmbeddedArtworkFiles(removedThumbs).catch(() => 0);
    }
  }, []);

  const clearTracks = useCallback(() => {
    artworkGenerationRef.current += 1;
    setTracks([]);
    tracksRef.current = [];
    setExportedSignatures({});
    setBatchProgress(null);
    setNotice(null);
    setErrorMessage(null);
    setIsResumedSession(false);
    setNetworkInterruption(null);
    setDismissedDuplicatePairs(new Set());
    void persistSessionNow([], exportModeRef.current);
    void clearEmbeddedArtworkCache().catch(() => 0);
  }, [persistSessionNow]);

  const lookupTrack = useCallback(
    async (id: string) => {
      const target = tracksRef.current.find((t) => t.id === id);
      if (!target) return;
      if (!isTauriEnvironment()) {
        setErrorMessage(t("library.desktopAppleMusicError"));
        return;
      }

      setErrorMessage(null);
      setTracks((prev) =>
        prev.map((item) =>
          item.id === id
            ? { ...item, status: "processing", reviewReason: undefined }
            : item,
        ),
      );

      try {
        const result = await lookupTrackMetadata(target.sourcePath);
        if (result.status === "matched" && result.metadata) {
          setTracks((prev) =>
            prev.map((item) =>
              item.id === id
                ? {
                    ...item,
                    status: "completed",
                    metadata: result.metadata,
                    reviewReason: undefined,
                    candidates: undefined,
                    lastQueryUsed: result.queryUsed,
                  }
                : item,
            ),
          );
          const identified = result.metadata;
          setNotice(() =>
            t("library.identifiedNotice", {
              artist: identified.artist,
              title: identified.title,
            }),
          );
        } else {
          setTracks((prev) =>
            prev.map((item) =>
              item.id === id
                ? {
                    ...item,
                    status: "needs_review",
                    reviewReason: result.reason,
                    candidates: result.candidates ?? [],
                    lastQueryUsed: result.queryUsed,
                  }
                : item,
            ),
          );
          if (result.reason) {
            setNotice(() => localizeBackendMessage(result.reason, getLanguage()));
          }
        }
      } catch (err) {
        const message =
          err instanceof Error ? err.message : t("library.appleMusicError");
        setTracks((prev) =>
          prev.map((item) =>
            item.id === id
              ? { ...item, status: "failed", reviewReason: message }
              : item,
          ),
        );
        setErrorMessage(message);
      }
    },
    [],
  );

  const buildInterruptionState = useCallback(
    (
      action: "lookup" | "export",
      summary: BatchSummary,
    ): NetworkInterruptionState => {
      const current = tracksRef.current;
      const exportedCount = current.filter(
        (t) => t.status === "completed" && Boolean(t.exportedPath),
      ).length;
      const readyToExportCount = current.filter(
        (t) => t.status === "completed" && !t.exportedPath,
      ).length;
      const pendingOrFailedCount = current.filter(
        (t) => t.status === "pending" || t.status === "failed",
      ).length;

      return {
        action,
        errorMessage:
          summary.networkErrorMessage ?? t("library.networkCutFallback"),
        remainingCount: Math.max(
          summary.remainingCount ?? 0,
          pendingOrFailedCount,
        ),
        readyToExportCount,
        exportedCount,
      };
    },
    [],
  );

  const startBatchLookup = useCallback(async (): Promise<BatchSummary | null> => {
    if (isRunningBatch || tracksRef.current.length === 0) return null;

    if (!isTauriEnvironment()) {
      setErrorMessage(t("library.desktopLookupError"));
      return null;
    }

    const targetTracks = tracksRef.current.filter(
      (item) => item.status === "pending" || item.status === "failed",
    );
    if (targetTracks.length === 0) {
      setNotice(() => t("library.allAlreadyAnalyzed"));
      return null;
    }

    const inputs: BatchTrackInput[] = targetTracks.map((t) => ({
      id: t.id,
      sourcePath: t.sourcePath,
      cachedMetadata: t.metadata,
      durationSecs: t.durationSecs,
    }));

    setErrorMessage(null);
    setNetworkInterruption(null);
    setBatchAction("lookup");
    setBatchProgress(null);

    try {
      stopRequestedRef.current = false;
      const summary = await runBatchLookup(inputs);

      // Toute piste restée en "processing" (Tier 2 non démarré après arrêt) repasse "En attente".
      let revertedCount = 0;
      const reverted = tracksRef.current.map((item) => {
        if (item.status !== "processing") return item;
        revertedCount += 1;
        return { ...item, status: "pending" as const };
      });
      if (revertedCount > 0) {
        tracksRef.current = reverted;
        setTracks(reverted);
      }
      await persistSessionNow(tracksRef.current, exportModeRef.current);

      if (stopRequestedRef.current && !summary.interruptedByNetwork) {
        const stoppedParts: Array<() => string> = [];
        if (summary.completedCount > 0) {
          stoppedParts.push(
            () => tp(
              "dock.identifiedCount.one",
              "dock.identifiedCount.other",
              summary.completedCount,
            ),
          );
        }
        if (summary.needsReviewCount > 0) {
          stoppedParts.push(
            () => t("dock.needsReviewCount", { count: summary.needsReviewCount }),
          );
        }
        const pendingLeft = tracksRef.current.filter(
          (item) => item.status === "pending",
        ).length;
        stoppedParts.push(() => t("dock.pendingCount", { count: pendingLeft }));
        setNotice(() => 
          t("library.lookupStopped", { parts: stoppedParts.map((part) => part()).join(" · ") }),
        );
        return summary;
      }

      if (summary.interruptedByNetwork) {
        setNetworkInterruption(buildInterruptionState("lookup", summary));
        setNotice(() => t("library.lookupPaused"));
        return summary;
      }

      const parts: Array<() => string> = [];
      if (summary.completedCount > 0) {
        parts.push(
          () => tp(
            "dock.identifiedCount.one",
            "dock.identifiedCount.other",
            summary.completedCount,
          ),
        );
      }
      if (summary.needsReviewCount > 0) {
        parts.push(
          () => t("dock.needsReviewCount", { count: summary.needsReviewCount }),
        );
      }
      if (summary.failedCount > 0) {
        parts.push(
          () => tp("dock.failedCount.one", "dock.failedCount.other", summary.failedCount),
        );
      }
      setNotice(() => 
        parts.length > 0
          ? t("library.lookupFinishedParts", { parts: parts.map((part) => part()).join(" · ") })
          : t("library.lookupFinished"),
      );
      return summary;
    } catch (err) {
      const message =
        err instanceof Error ? err.message : t("library.batchLookupError");
      setErrorMessage(message);
      return null;
    } finally {
      setBatchAction(null);
    }
  }, [buildInterruptionState, isRunningBatch, persistSessionNow]);

  const stopBatchLookup = useCallback(async () => {
    if (batchActionRef.current !== "lookup") return;
    stopRequestedRef.current = true;
    try {
      await cancelBatchLookup();
    } catch {
      // Arrêt best-effort : le lot se termine de toute façon proprement.
    }
  }, []);

  const startBatchPipeline = useCallback(
    async (
      mode: ExportMode,
      options?: { forceAll?: boolean; onlyIdentified?: boolean },
    ): Promise<BatchSummary | null> => {
      const currentTracks = tracksRef.current;
      if (isRunningBatch || currentTracks.length === 0) return null;

      if (!isTauriEnvironment()) {
        setErrorMessage(t("library.desktopExportError"));
        return null;
      }

      const forceAll = options?.forceAll ?? false;
      const onlyIdentified = options?.onlyIdentified ?? false;
      const activeSig = [
        mode,
        hardwareProfileRef.current,
        formatModeRef.current,
        normalizationModeRef.current,
        keyFormatRef.current,
        customExportDirRef.current ?? "",
      ].join("|");
      const sigMap = exportedSignaturesRef.current;

      const identifiedTracks = currentTracks.filter(
        (t) =>
          t.status === "completed" &&
          (!t.exportedPath || sigMap[t.id] !== activeSig),
      );
      const allCompletedTracks = currentTracks.filter(
        (t) => t.status === "completed",
      );
      const pendingOrFailed = currentTracks.filter(
        (t) => t.status === "pending" || t.status === "failed",
      );
      const targetTracks = onlyIdentified
        ? currentTracks.filter((t) => t.status === "completed" && !t.exportedPath)
        : forceAll
          ? currentTracks
          : identifiedTracks.length > 0
            ? identifiedTracks
            : pendingOrFailed.length > 0
              ? pendingOrFailed
              : allCompletedTracks;

      if (targetTracks.length === 0) {
        setNotice(() => t("library.noTracksReadyToExport"));
        return null;
      }

      if (forceAll) {
        const targetIds = new Set(targetTracks.map((t) => t.id));
        setTracks((prev) =>
          prev.map((item) =>
            targetIds.has(item.id)
              ? {
                  ...item,
                  status: item.metadata ? "completed" : "pending",
                  exportedPath: undefined,
                  reviewReason: undefined,
                }
              : item,
          ),
        );
      }

      const inputs: BatchTrackInput[] = targetTracks.map((t) => ({
        id: t.id,
        sourcePath: t.sourcePath,
        cachedMetadata:
          t.status === "needs_review" || t.status === "failed"
            ? undefined
            : t.metadata,
        localArtworkPath: t.localArtworkPath,
        durationSecs: t.durationSecs,
      }));

      setErrorMessage(null);
      setNetworkInterruption(null);
      setBatchAction("export");
      setBatchProgress(null);

      try {
        const summary = await runBatchPipeline(
          inputs,
          mode,
          formatModeRef.current,
          hardwareProfileRef.current,
          customExportDirRef.current,
          normalizationModeRef.current,
          keyFormatRef.current,
        );
        if (summary.completedCount > 0) {
          setExportedSignatures((prev) => {
            const next = { ...prev };
            for (const track of tracksRef.current) {
              if (track.status === "completed" && track.exportedPath) {
                next[track.id] = activeSig;
              }
            }
            return next;
          });
        }
        await persistSessionNow(tracksRef.current, mode);

        if (summary.interruptedByNetwork) {
          setNetworkInterruption(buildInterruptionState("export", summary));
          setNotice(() => t("library.exportPaused"));
          return summary;
        }

        const parts: Array<() => string> = [
          () => tp(
            "dock.exportedCount.one",
            "dock.exportedCount.other",
            summary.completedCount,
          ),
        ];
        if (summary.needsReviewCount > 0) {
          parts.push(
            () => t("dock.needsReviewCount", { count: summary.needsReviewCount }),
          );
        }
        if (summary.failedCount > 0) {
          parts.push(
            () => tp(
              "dock.failedCount.one",
              "dock.failedCount.other",
              summary.failedCount,
            ),
          );
        }
        setNotice(() => t("library.batchFinished", { parts: parts.map((part) => part()).join(" · ") }));
        return summary;
      } catch (err) {
        const message =
          err instanceof Error ? err.message : t("library.batchError");
        setErrorMessage(message);
        return null;
      } finally {
        setBatchAction(null);
      }
    },
    [buildInterruptionState, isRunningBatch, persistSessionNow],
  );

  const retryInterruptedBatch = useCallback(async (): Promise<BatchSummary | null> => {
    const action = networkInterruption?.action ?? "lookup";
    setNetworkInterruption(null);
    if (action === "export") {
      return startBatchPipeline(exportModeRef.current);
    }
    return startBatchLookup();
  }, [networkInterruption, startBatchLookup, startBatchPipeline]);

  const exportReadyTracksFromInterruption =
    useCallback(async (): Promise<BatchSummary | null> => {
      setNetworkInterruption(null);
      return startBatchPipeline(exportModeRef.current, {
        onlyIdentified: true,
      });
    }, [startBatchPipeline]);

  const quitAfterSaving = useCallback(async () => {
    await persistSessionNow(tracksRef.current, exportModeRef.current);
    setNetworkInterruption(null);
    if (isTauriEnvironment()) {
      await exitApp();
    }
  }, [persistSessionNow]);

  const openExportFolder = useCallback(async () => {
    setErrorMessage(null);
    if (!isTauriEnvironment()) {
      setErrorMessage(t("library.desktopOpenFolderError"));
      return;
    }

    try {
      const openedPath = await openExportDirectory(customExportDirRef.current);
      setNotice(() => t("library.exportFolderOpened", { path: openedPath }));
    } catch (err) {
      setErrorMessage(
        err instanceof Error ? err.message : t("library.openExportFolderError"),
      );
    }
  }, []);

  const revealExportedFile = useCallback(async (path: string) => {
    setErrorMessage(null);
    if (!isTauriEnvironment()) {
      setErrorMessage(t("library.desktopRevealError"));
      return;
    }

    try {
      await revealInFileManager(path);
    } catch (err) {
      setErrorMessage(
        err instanceof Error ? err.message : t("library.revealFileError"),
      );
    }
  }, []);

  const validateTrackFromReview = useCallback(
    (trackId: string, metadata: TrackMetadata, localArtworkPath?: string) => {
      setErrorMessage(null);
      setTracks((prev) =>
        prev.map((item) =>
          item.id === trackId
            ? {
                ...item,
                status: "completed",
                metadata,
                localArtworkPath: localArtworkPath || undefined,
                exportedPath: undefined,
                reviewReason: undefined,
                candidates: undefined,
              }
            : item,
        ),
      );
      setNotice(() => 
        t("library.validatedNotice", {
          artist: metadata.artist,
          title: metadata.title,
        }),
      );
    },
    [],
  );

  const resolveTrackFromReview = useCallback(
    (trackId: string, result: ManualExportResult, localArtworkPath?: string) => {
      setErrorMessage(null);
      setTracks((prev) =>
        prev.map((item) =>
          item.id === trackId
            ? {
                ...item,
                status: "completed",
                metadata: result.metadata,
                exportedPath: result.exportedPath,
                localArtworkPath: result.metadata.artworkUrl
                  ? undefined
                  : localArtworkPath || item.localArtworkPath,
                reviewReason: undefined,
                candidates: undefined,
              }
            : item,
        ),
      );
      setExportedSignatures((prev) => ({
        ...prev,
        [trackId]: currentExportSignatureRef.current,
      }));
      setNotice(() => 
        t("library.exportedFromReviewNotice", {
          artist: result.metadata.artist,
          title: result.metadata.title,
        }),
      );
    },
    [],
  );

  // Listen to background embedded artwork extraction batches from Rust
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let active = true;

    subscribeToTrackArtworks((batch) => {
      if (!active || batch.length === 0) return;
      const expectedGen = artworkGenerationRef.current;
      const byId = new Map<string, string>();
      for (const item of batch) {
        byId.set(item.trackId, item.embeddedArtworkPath);
      }
      setTracks((prev) => {
        if (prev.length === 0 || artworkGenerationRef.current !== expectedGen) {
          return prev;
        }
        let changed = false;
        const next = prev.map((track) => {
          const art = byId.get(track.id);
          if (!art || track.embeddedArtworkPath === art) return track;
          changed = true;
          return { ...track, embeddedArtworkPath: art };
        });
        if (!changed) return prev;
        tracksRef.current = next;
        return next;
      });
    }).then((fn) => {
      if (active) {
        unlisten = fn;
      } else {
        fn();
      }
    });

    return () => {
      active = false;
      if (unlisten) unlisten();
    };
  }, []);

  // Listen to real-time pipeline progress events (single + batched) from Rust + coalesced cache.json persistence
  useEffect(() => {
    let unlistenSingle: (() => void) | undefined;
    let unlistenBatch: (() => void) | undefined;
    let active = true;

    const applyProgressBatch = (events: PipelineProgressEvent[]) => {
      if (!active || events.length === 0) return;

      const latestProgress = events[events.length - 1];
      setBatchProgress(latestProgress);

      const updatesById = new Map<string, PipelineProgressEvent>();
      let hasPersistableUpdate = false;
      for (const ev of events) {
        updatesById.set(ev.trackId, ev);
        if (ev.trackStatus !== "processing") {
          hasPersistableUpdate = true;
        }
      }

      setTracks((prev) => {
        if (prev.length === 0) return prev;
        let changed = false;
        const next = prev.map((item) => {
          const event = updatesById.get(item.id);
          if (!event) return item;
          changed = true;
          const clearReview =
            event.trackStatus === "processing" ||
            event.trackStatus === "completed";
          const clearStaleExportPath =
            event.trackStatus === "needs_review" ||
            event.trackStatus === "failed" ||
            (event.trackStatus === "processing" &&
              batchActionRef.current === "export");
          return {
            ...item,
            status: event.trackStatus,
            metadata: event.metadata ?? item.metadata,
            exportedPath: event.exportedPath
              ? event.exportedPath
              : clearStaleExportPath
                ? undefined
                : item.exportedPath,
            reviewReason: clearReview ? undefined : event.reviewReason,
            candidates: clearReview
              ? undefined
              : event.candidates && event.candidates.length > 0
                ? event.candidates
                : item.candidates,
            lastQueryUsed: event.queryUsed ?? item.lastQueryUsed,
          };
        });
        if (!changed) return prev;
        tracksRef.current = next;
        if (hasPersistableUpdate && sessionReadyRef.current) {
          scheduleBatchPersist();
        }
        return next;
      });
    };

    subscribeToPipelineProgress((event) => {
      applyProgressBatch([event]);
    }).then((fn) => {
      if (active) {
        unlistenSingle = fn;
      } else {
        fn();
      }
    });

    subscribeToPipelineProgressBatch((events) => {
      applyProgressBatch(events);
    }).then((fn) => {
      if (active) {
        unlistenBatch = fn;
      } else {
        fn();
      }
    });

    return () => {
      active = false;
      if (unlistenSingle) unlistenSingle();
      if (unlistenBatch) unlistenBatch();
    };
  }, [scheduleBatchPersist]);

  // Native Tauri 2 Drag & Drop listener + Browser preview fallback
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let active = true;

    subscribeToWindowDragDrop({
      onEnter: () => {
        if (active) setIsDraggingOver(true);
      },
      onLeave: () => {
        if (active) setIsDraggingOver(false);
      },
      onDrop: (paths) => {
        if (active) {
          void importNativePaths(paths);
        }
      },
    }).then((fn) => {
      if (active) {
        unlisten = fn;
      } else {
        fn();
      }
    });

    const handleDragOver = (event: DragEvent) => {
      event.preventDefault();
      if (!isTauriEnvironment()) {
        setIsDraggingOver(true);
      }
    };

    const handleDragLeave = (event: DragEvent) => {
      if (!isTauriEnvironment() && event.relatedTarget === null) {
        setIsDraggingOver(false);
      }
    };

    const handleDrop = (event: DragEvent) => {
      event.preventDefault();
      if (!isTauriEnvironment()) {
        setIsDraggingOver(false);
        if (event.dataTransfer?.files && event.dataTransfer.files.length > 0) {
          importBrowserFiles(event.dataTransfer.files);
        }
      }
    };

    window.addEventListener("dragover", handleDragOver);
    window.addEventListener("dragleave", handleDragLeave);
    window.addEventListener("drop", handleDrop);

    return () => {
      active = false;
      if (unlisten) unlisten();
      window.removeEventListener("dragover", handleDragOver);
      window.removeEventListener("dragleave", handleDragLeave);
      window.removeEventListener("drop", handleDrop);
    };
  }, [importNativePaths, importBrowserFiles]);

  const totalSizeBytes = useMemo(
    () => tracks.reduce((sum, item) => sum + item.sizeBytes, 0),
    [tracks],
  );

  const totalSizeLabel = useMemo(
    () => formatFileSize(totalSizeBytes, language),
    [totalSizeBytes, language],
  );

  const protectedCount = useMemo(
    () => tracks.filter((item) => item.hasProtectedKeyword).length,
    [tracks],
  );

  const queueStats = useMemo<QueueStats>(() => {
    let pendingCount = 0;
    let identifiedCount = 0;
    let exportedCount = 0;
    let needsReviewCount = 0;
    let failedCount = 0;
    let processingCount = 0;
    let identifiableCount = 0;
    let readyForCurrentConfigCount = 0;
    let totalCompletedCount = 0;

    for (const item of tracks) {
      if (item.status === "completed") {
        totalCompletedCount += 1;
        if (item.exportedPath) {
          exportedCount += 1;
          if (exportedSignatures[item.id] !== currentExportSignature) {
            readyForCurrentConfigCount += 1;
          }
        } else {
          identifiedCount += 1;
          readyForCurrentConfigCount += 1;
        }
      } else if (item.status === "needs_review") {
        needsReviewCount += 1;
      } else if (item.status === "failed") {
        failedCount += 1;
      } else if (item.status === "processing") {
        processingCount += 1;
      } else {
        pendingCount += 1;
      }

      if (item.status === "pending" || item.status === "failed") {
        identifiableCount += 1;
      }
    }

    const isReexportMode =
      readyForCurrentConfigCount === 0 &&
      identifiableCount === 0 &&
      totalCompletedCount > 0;

    const exportableCount =
      readyForCurrentConfigCount > 0
        ? readyForCurrentConfigCount
        : identifiableCount > 0
          ? identifiableCount
          : totalCompletedCount;

    return {
      totalCount: tracks.length,
      pendingCount,
      identifiedCount,
      exportedCount,
      needsReviewCount,
      failedCount,
      processingCount,
      identifiableCount,
      exportableCount,
      isReexportMode,
    };
  }, [tracks, exportedSignatures, currentExportSignature]);

  const reviewCount = queueStats.needsReviewCount + queueStats.failedCount;

  return {
    tracks,
    queueStats,
    isScanning,
    isRunningBatch,
    batchAction,
    isDraggingOver,
    batchProgress,
    notice,
    errorMessage,
    clearError: () => setErrorMessage(null),
    totalSizeLabel,
    protectedCount,
    reviewCount,
    pendingSessionSummary,
    isResumedSession,
    resumePreviousSession,
    startNewSession,
    networkInterruption,
    dismissNetworkInterruption: () => setNetworkInterruption(null),
    retryInterruptedBatch,
    exportReadyTracksFromInterruption,
    quitAfterSaving,
    duplicateGroups,
    duplicateGroupByTrackId,
    dismissedDuplicatePairs,
    dismissDuplicatePair,
    dismissDuplicateGroup,
    albumConsistencyReport,
    harmonizeAlbumConsistency,
    pickFolder,
    pickFiles,
    removeTrack,
    removeTracks,
    clearTracks,
    lookupTrack,
    startBatchLookup,
    stopBatchLookup,
    startBatchPipeline,
    openExportFolder,
    revealExportedFile,
    validateTrackFromReview,
    resolveTrackFromReview,
    importBrowserFiles,
    browserFileInputRef,
    browserFolderInputRef,
  };
}
