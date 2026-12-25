import { convertFileSrc, invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open } from "@tauri-apps/plugin-dialog";
import { getLanguage, t, type Language } from "../i18n";
import type {
  AiConfig,
  AiConnectionTestResult,
  AiPlaylistProposal,
  AiProvider,
  AlbumConsistencyReport,
  AlbumTracklistResult,
  ApiKeysSettings,
  ArtworkCandidate,
  ArtworkExtractInput,
  AudioNormalizationMode,
  AudioTrackItem,
  BatchSummary,
  BatchTrackInput,
  BinaryDependencyStatus,
  DependencyProgressEvent,
  DependencyTool,
  DetectedKeyResult,
  DuplicateGroup,
  ExistingTrackTags,
  ExportFormatMode,
  ExportMode,
  FfmpegStatus,
  GlassTint,
  HardwareProfile,
  HealthStatus,
  KeyFormat,
  LibraryIndexExportResult,
  LibraryIndexFormat,
  M3u8ExportResult,
  M3u8TargetMode,
  McpServerStatus,
  ManualExportInput,
  ManualExportResult,
  MetadataLookupResult,
  MetadataSource,
  PipelineProgressEvent,
  Playlist,
  PlaylistTrackInput,
  PlaylistsUpdatedEvent,
  QuickSearchSource,
  RuntimeDependenciesStatus,
  RuntimeDependencyUpdates,
  ScanResult,
  SessionCache,
  SessionCacheSummary,
  ThemeMode,
  TrackCandidate,
  TrackEmbeddedArtwork,
} from "../types/track";

const AUDIO_EXTENSIONS = ["mp3", "m4a", "aac", "flac", "wav"];
const ARTWORK_EXTENSIONS = ["jpg", "jpeg", "png", "webp"];
const PIPELINE_PROGRESS_EVENT = "pipeline://progress";
const PIPELINE_PROGRESS_BATCH_EVENT = "pipeline://progress-batch";
const TRACK_ARTWORKS_EVENT = "tracks://artworks";
const DEPS_PROGRESS_EVENT = "deps://progress";
const MCP_STATUS_CHANGED_EVENT = "mcp-status-changed";
const PLAYLISTS_UPDATED_EVENT = "playlists-updated";

export function isTauriEnvironment(): boolean {
  return isTauri();
}

export function toLocalAssetUrl(filePath: string): string {
  return isTauri() ? convertFileSrc(filePath) : filePath;
}

export async function checkBackendHealth(): Promise<HealthStatus> {
  return invoke<HealthStatus>("health_check");
}

export async function syncWindowAppearance(
  theme: ThemeMode,
  glassTint: GlassTint,
): Promise<string | null> {
  if (!isTauri()) return null;
  return invoke<string>("sync_window_appearance", { theme, glassTint });
}

export async function checkFfmpegStatus(): Promise<FfmpegStatus> {
  return invoke<FfmpegStatus>("check_ffmpeg_status");
}

export async function checkRuntimeDependencies(): Promise<RuntimeDependenciesStatus> {
  return invoke<RuntimeDependenciesStatus>("check_runtime_dependencies");
}

export async function installOrUpdateDependency(
  tool: DependencyTool,
): Promise<BinaryDependencyStatus> {
  return invoke<BinaryDependencyStatus>("install_or_update_dependency", {
    tool,
  });
}

export async function checkDependencyUpdates(): Promise<RuntimeDependencyUpdates> {
  return invoke<RuntimeDependencyUpdates>("check_dependency_updates");
}

export async function removeManagedDependency(
  tool: DependencyTool,
): Promise<BinaryDependencyStatus> {
  return invoke<BinaryDependencyStatus>("remove_managed_dependency", {
    tool,
  });
}

export async function subscribeToDependencyProgress(
  onProgress: (event: DependencyProgressEvent) => void,
): Promise<() => void> {
  if (!isTauri()) {
    return () => {};
  }

  const unlisten = await listen<DependencyProgressEvent>(
    DEPS_PROGRESS_EVENT,
    (event) => {
      if (event.payload) {
        onProgress(event.payload);
      }
    },
  );
  return unlisten;
}

export async function scanAudioPaths(paths: string[]): Promise<ScanResult> {
  return invoke<ScanResult>("scan_audio_paths", { paths });
}

export async function readTrackTags(
  sourcePath: string,
): Promise<ExistingTrackTags> {
  return invoke<ExistingTrackTags>("read_track_tags", { sourcePath });
}

export async function probeAudioDuration(
  sourcePath: string,
): Promise<number | null> {
  if (!isTauri()) return null;
  return invoke<number | null>("probe_audio_duration", { sourcePath });
}

export async function lookupTrackMetadata(
  sourcePath: string,
): Promise<MetadataLookupResult> {
  return invoke<MetadataLookupResult>("lookup_track_metadata", { sourcePath });
}

export async function runBatchLookup(
  tracks: BatchTrackInput[],
): Promise<BatchSummary> {
  return invoke<BatchSummary>("run_batch_lookup", { tracks });
}

export async function cancelBatchLookup(): Promise<boolean> {
  if (!isTauri()) return false;
  return invoke<boolean>("cancel_batch_lookup");
}

export async function runBatchPipeline(
  tracks: BatchTrackInput[],
  exportMode: ExportMode,
  formatMode?: ExportFormatMode,
  hardwareProfile?: HardwareProfile,
  exportDir?: string | null,
  normalizationMode?: AudioNormalizationMode,
  keyFormat?: KeyFormat,
): Promise<BatchSummary> {
  return invoke<BatchSummary>("run_batch_pipeline", {
    tracks,
    exportMode,
    formatMode,
    hardwareProfile,
    normalizationMode,
    keyFormat,
    exportDir: exportDir || undefined,
  });
}

export async function detectTrackKey(
  sourcePath: string,
  durationSecs?: number,
): Promise<DetectedKeyResult | null> {
  return invoke<DetectedKeyResult | null>("detect_track_key", {
    sourcePath,
    durationSecs,
  });
}

export async function getDefaultExportDirectory(): Promise<string> {
  return invoke<string>("get_default_export_directory");
}

export async function openExportDirectory(
  exportDir?: string | null,
): Promise<string> {
  return invoke<string>("open_export_directory", {
    exportDir: exportDir || undefined,
  });
}

export async function openExportDirectoryDialog(): Promise<string | null> {
  const result = await open({
    directory: true,
    multiple: false,
    title: t("dialog.exportDirTitle"),
  });
  const normalized = normalizeDialogResult(result);
  return normalized[0] ?? null;
}

export async function revealInFileManager(path: string): Promise<void> {
  return invoke<void>("reveal_in_file_manager", { path });
}

export async function extractEmbeddedArtworks(
  tracks: ArtworkExtractInput[],
): Promise<void> {
  if (!isTauri() || tracks.length === 0) return;
  return invoke<void>("extract_embedded_artworks", { tracks });
}

export async function clearEmbeddedArtworkCache(): Promise<number> {
  if (!isTauri()) return 0;
  return invoke<number>("clear_embedded_artwork_cache");
}

export async function removeEmbeddedArtworkFiles(
  paths: string[],
): Promise<number> {
  if (!isTauri() || paths.length === 0) return 0;
  return invoke<number>("remove_embedded_artwork_files", { paths });
}

export async function subscribeToTrackArtworks(
  onBatch: (items: TrackEmbeddedArtwork[]) => void,
): Promise<() => void> {
  if (!isTauri()) {
    return () => {};
  }

  const unlisten = await listen<TrackEmbeddedArtwork[]>(
    TRACK_ARTWORKS_EVENT,
    (event) => {
      if (Array.isArray(event.payload) && event.payload.length > 0) {
        onBatch(event.payload);
      }
    },
  );

  return unlisten;
}

export async function searchAppleMusicCandidates(
  query: string,
): Promise<TrackCandidate[]> {
  return invoke<TrackCandidate[]>("search_apple_music_candidates", { query });
}

export async function searchYtdlpCandidates(
  query: string,
): Promise<TrackCandidate[]> {
  return invoke<TrackCandidate[]>("search_ytdlp_candidates", { query });
}

export async function searchTrackCandidates(
  source: QuickSearchSource,
  query: string,
): Promise<TrackCandidate[]> {
  return invoke<TrackCandidate[]>("search_track_candidates", { source, query });
}

export async function fetchAlbumTracklist(params: {
  source?: MetadataSource;
  albumId?: string;
  album: string;
  artist: string;
  storefront?: string;
}): Promise<AlbumTracklistResult> {
  return invoke<AlbumTracklistResult>("fetch_album_tracklist", {
    source: params.source ?? undefined,
    albumId: params.albumId || undefined,
    album: params.album,
    artist: params.artist,
    storefront: params.storefront || undefined,
  });
}

export async function searchArtworkCandidates(
  query: string,
): Promise<ArtworkCandidate[]> {
  return invoke<ArtworkCandidate[]>("search_artwork_candidates", { query });
}

export async function getApiKeysSettings(): Promise<ApiKeysSettings> {
  return invoke<ApiKeysSettings>("get_api_keys_settings");
}

export async function saveGeniusApiKey(
  apiKey: string,
): Promise<ApiKeysSettings> {
  return invoke<ApiKeysSettings>("save_genius_api_key", { apiKey });
}

export async function saveDiscogsToken(
  token: string,
): Promise<ApiKeysSettings> {
  return invoke<ApiKeysSettings>("save_discogs_token", { token });
}

export async function exportManualTrack(
  input: ManualExportInput,
): Promise<ManualExportResult> {
  return invoke<ManualExportResult>("export_manual_track", { input });
}

export async function getSessionCacheSummary(): Promise<SessionCacheSummary> {
  return invoke<SessionCacheSummary>("get_session_cache_summary");
}

export async function loadSessionCache(): Promise<SessionCache | null> {
  return invoke<SessionCache | null>("load_session_cache");
}

export async function saveSessionCache(session: SessionCache): Promise<void> {
  return invoke<void>("save_session_cache", { session });
}

export async function clearSessionCache(): Promise<void> {
  return invoke<void>("clear_session_cache");
}

export async function detectDuplicateGroups(
  tracks: AudioTrackItem[],
): Promise<DuplicateGroup[]> {
  return invoke<DuplicateGroup[]>("detect_duplicate_groups", { tracks });
}

export async function checkAlbumConsistency(
  tracks: AudioTrackItem[],
): Promise<AlbumConsistencyReport> {
  return invoke<AlbumConsistencyReport>("check_album_consistency", { tracks });
}

export async function listPlaylists(): Promise<Playlist[]> {
  return invoke<Playlist[]>("list_playlists");
}

export async function createPlaylist(
  name: string,
  description?: string,
): Promise<Playlist> {
  return invoke<Playlist>("create_playlist", { name, description });
}

export async function renamePlaylist(
  playlistId: string,
  name: string,
  description?: string,
): Promise<Playlist> {
  return invoke<Playlist>("rename_playlist", { playlistId, name, description });
}

export async function updatePlaylistDetails(
  playlistId: string,
  name: string,
  description: string | null,
): Promise<Playlist> {
  return invoke<Playlist>("update_playlist_details", {
    playlistId,
    name,
    description,
  });
}

export async function setPlaylistCover(
  playlistId: string,
  sourceImagePath: string,
): Promise<Playlist> {
  return invoke<Playlist>("set_playlist_cover", {
    playlistId,
    sourceImagePath,
  });
}

export async function clearPlaylistCover(
  playlistId: string,
): Promise<Playlist> {
  return invoke<Playlist>("clear_playlist_cover", { playlistId });
}

export async function deletePlaylist(playlistId: string): Promise<Playlist[]> {
  return invoke<Playlist[]>("delete_playlist", { playlistId });
}

export async function reorderPlaylists(
  orderedIds: string[],
): Promise<Playlist[]> {
  return invoke<Playlist[]>("reorder_playlists", { orderedIds });
}

export async function addTracksToPlaylist(
  playlistId: string,
  tracks: PlaylistTrackInput[],
): Promise<Playlist> {
  return invoke<Playlist>("add_tracks_to_playlist", { playlistId, tracks });
}

export async function removeTrackFromPlaylist(
  playlistId: string,
  trackEntryId: string,
): Promise<Playlist> {
  return invoke<Playlist>("remove_track_from_playlist", {
    playlistId,
    trackEntryId,
  });
}

export async function reorderPlaylistTracks(
  playlistId: string,
  orderedTrackIds: string[],
): Promise<Playlist> {
  return invoke<Playlist>("reorder_playlist_tracks", {
    playlistId,
    orderedTrackIds,
  });
}

export async function transferTrackBetweenPlaylists(
  sourcePlaylistId: string,
  targetPlaylistId: string,
  trackEntryId: string,
  copy: boolean,
): Promise<Playlist[]> {
  return invoke<Playlist[]>("transfer_track_between_playlists", {
    sourcePlaylistId,
    targetPlaylistId,
    trackEntryId,
    copy,
  });
}

export async function exportPlaylistM3u8(options: {
  playlistId?: string | null;
  mode: M3u8TargetMode;
  targetDir?: string | null;
  exportDir?: string | null;
}): Promise<M3u8ExportResult> {
  return invoke<M3u8ExportResult>("export_playlist_m3u8", {
    playlistId: options.playlistId ?? undefined,
    mode: options.mode,
    targetDir: options.targetDir || undefined,
    exportDir: options.exportDir || undefined,
  });
}

export async function exportLibraryIndex(options: {
  tracks: AudioTrackItem[];
  format: LibraryIndexFormat;
  targetDir?: string | null;
  exportDir?: string | null;
}): Promise<LibraryIndexExportResult> {
  return invoke<LibraryIndexExportResult>("export_library_index", {
    tracks: options.tracks,
    format: options.format,
    targetDir: options.targetDir || undefined,
    exportDir: options.exportDir || undefined,
  });
}

export async function openPlaylistExportDirDialog(): Promise<string | null> {
  const result = await open({
    directory: true,
    multiple: false,
    title: t("dialog.playlistExportDirTitle"),
  });
  const normalized = normalizeDialogResult(result);
  return normalized[0] ?? null;
}

export async function startMcpServer(port?: number): Promise<McpServerStatus> {
  return invoke<McpServerStatus>("start_mcp_server", {
    port: port ?? undefined,
  });
}

export async function stopMcpServer(): Promise<McpServerStatus> {
  return invoke<McpServerStatus>("stop_mcp_server");
}

export async function getMcpStatus(): Promise<McpServerStatus> {
  return invoke<McpServerStatus>("get_mcp_status");
}

export async function disconnectMcpClient(
  sessionId: string,
): Promise<McpServerStatus> {
  return invoke<McpServerStatus>("disconnect_mcp_client", { sessionId });
}

export async function syncMcpLibrarySnapshot(
  tracks: AudioTrackItem[],
): Promise<number> {
  if (!isTauri()) return tracks.length;
  return invoke<number>("sync_mcp_library_snapshot", { tracks });
}

export async function subscribeToMcpStatus(
  onStatus: (status: McpServerStatus) => void,
): Promise<() => void> {
  if (!isTauri()) {
    return () => {};
  }
  const unlisten = await listen<McpServerStatus>(
    MCP_STATUS_CHANGED_EVENT,
    (event) => {
      if (event.payload) {
        onStatus(event.payload);
      }
    },
  );
  return unlisten;
}

export async function subscribeToPlaylistsUpdated(
  onUpdated: (payload: PlaylistsUpdatedEvent) => void,
): Promise<() => void> {
  if (!isTauri()) {
    return () => {};
  }
  const unlisten = await listen<PlaylistsUpdatedEvent>(
    PLAYLISTS_UPDATED_EVENT,
    (event) => {
      if (event.payload) {
        onUpdated(event.payload);
      }
    },
  );
  return unlisten;
}

export async function aiGetConfig(): Promise<AiConfig> {
  return invoke<AiConfig>("ai_get_config");
}

export async function aiSaveConfig(config: AiConfig): Promise<AiConfig> {
  return invoke<AiConfig>("ai_save_config", { config });
}

export async function aiSetApiKey(
  provider: AiProvider,
  apiKey: string,
): Promise<boolean> {
  return invoke<boolean>("ai_set_api_key", { provider, apiKey });
}

export async function aiDeleteApiKey(provider: AiProvider): Promise<boolean> {
  return invoke<boolean>("ai_delete_api_key", { provider });
}

export async function aiHasApiKey(provider: AiProvider): Promise<boolean> {
  if (!isTauri()) return false;
  return invoke<boolean>("ai_has_api_key", { provider });
}

export async function aiTestConnection(
  config?: AiConfig,
): Promise<AiConnectionTestResult> {
  return invoke<AiConnectionTestResult>("ai_test_connection", {
    config: config ?? undefined,
  });
}

export async function aiGeneratePlaylistProposal(
  prompt: string,
  config?: AiConfig,
  uiLanguage: Language = getLanguage(),
): Promise<AiPlaylistProposal> {
  return invoke<AiPlaylistProposal>("ai_generate_playlist_proposal", {
    prompt,
    config: config ?? undefined,
    uiLanguage,
  });
}

export async function exitApp(): Promise<void> {
  return invoke<void>("exit_app");
}

export async function openArtworkFileDialog(): Promise<string | null> {
  const result = await open({
    directory: false,
    multiple: false,
    title: t("dialog.artworkTitle"),
    filters: [
      {
        name: t("dialog.artworkFilter"),
        extensions: ARTWORK_EXTENSIONS,
      },
    ],
  });
  const normalized = normalizeDialogResult(result);
  return normalized[0] ?? null;
}

export async function subscribeToPipelineProgress(
  onProgress: (event: PipelineProgressEvent) => void,
): Promise<() => void> {
  if (!isTauri()) {
    return () => {};
  }

  const unlisten = await listen<PipelineProgressEvent>(
    PIPELINE_PROGRESS_EVENT,
    (event) => {
      onProgress(event.payload);
    },
  );

  return unlisten;
}

export async function subscribeToPipelineProgressBatch(
  onBatch: (events: PipelineProgressEvent[]) => void,
): Promise<() => void> {
  if (!isTauri()) {
    return () => {};
  }

  const unlisten = await listen<PipelineProgressEvent[]>(
    PIPELINE_PROGRESS_BATCH_EVENT,
    (event) => {
      if (Array.isArray(event.payload) && event.payload.length > 0) {
        onBatch(event.payload);
      }
    },
  );

  return unlisten;
}

function normalizeDialogResult(result: string | string[] | null): string[] {
  if (!result) return [];
  return Array.isArray(result) ? result : [result];
}

export async function openFolderDialog(): Promise<string[]> {
  const result = await open({
    directory: true,
    multiple: true,
    title: t("dialog.folderTitle"),
  });
  return normalizeDialogResult(result);
}

export async function openAudioFilesDialog(): Promise<string[]> {
  const result = await open({
    directory: false,
    multiple: true,
    title: t("dialog.audioFilesTitle"),
    filters: [
      {
        name: t("dialog.audioFilesFilter"),
        extensions: AUDIO_EXTENSIONS,
      },
    ],
  });
  return normalizeDialogResult(result);
}

export interface DragDropHandlers {
  onEnter: () => void;
  onLeave: () => void;
  onDrop: (paths: string[]) => void;
}

export async function subscribeToWindowDragDrop(
  handlers: DragDropHandlers,
): Promise<() => void> {
  if (!isTauri()) {
    return () => {};
  }

  const appWindow = getCurrentWindow();
  const unlisten = await appWindow.onDragDropEvent((event) => {
    const payload = event.payload;
    if (payload.type === "enter" || payload.type === "over") {
      handlers.onEnter();
    } else if (payload.type === "drop") {
      handlers.onLeave();
      if (payload.paths.length > 0) {
        handlers.onDrop(payload.paths);
      }
    } else if (payload.type === "leave") {
      handlers.onLeave();
    }
  });

  return unlisten;
}
