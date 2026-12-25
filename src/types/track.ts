export type ExportMode = "flat" | "dynamic";

export type ExportFormatMode =
  | "passthrough"
  | "force_mp3"
  | "mp3_192"
  | "mp3_128"
  | "aac_256";

export type HardwareProfile = "standard" | "ipod" | "psp";

export type AudioNormalizationMode = "off" | "replay_gain" | "loudnorm";

export type KeyFormat = "camelot" | "classic";

export interface DetectedKeyResult {
  standard: string;
  camelot: string;
}

export type ThemeMode = "dark" | "light";

export type GlassTint = "clear" | "tinted";

export type AppView =
  | "library"
  | "playlists"
  | "review"
  | "duplicates"
  | "settings";

export type ReleaseType =
  | "album"
  | "single"
  | "ep"
  | "compilation"
  | "soundtrack"
  | "live"
  | "unknown";

export interface AlbumConsistencyIssue {
  albumKey: string;
  albumDisplay: string;
  field: "album_artist" | "album" | "genre" | string;
  values: string[];
  recommendedValue: string;
  affectedTrackIds: string[];
}

export interface AlbumConsistencyReport {
  totalAlbumsChecked: number;
  issues: AlbumConsistencyIssue[];
  hasIssues: boolean;
}

export type TrackStatus =
  | "pending"
  | "processing"
  | "completed"
  | "needs_review"
  | "failed";

export type MetadataSource =
  | "apple_music"
  | "deezer"
  | "music_brainz"
  | "yt_dlp"
  | "genius"
  | "discogs"
  | "manual";

export interface TrackMetadata {
  title: string;
  artist: string;
  albumArtist: string;
  album: string;
  trackNumber?: number;
  trackTotal?: number;
  discNumber?: number;
  discTotal?: number;
  year?: number;
  genre?: string;
  artworkUrl?: string;
  isCompilation: boolean;
  source?: MetadataSource;
  lyrics?: string;
  syncedLyrics?: string;
  bpm?: number;
  initialKey?: string;
  musicalKey?: string;
  camelotKey?: string;
}

export interface AudioTrackItem {
  id: string;
  sourcePath: string;
  fileName: string;
  parentFolder: string;
  extension: string;
  sizeBytes: number;
  hasProtectedKeyword: boolean;
  status: TrackStatus;
  metadata?: TrackMetadata;
  exportedPath?: string;
  localArtworkPath?: string;
  embeddedArtworkPath?: string;
  reviewReason?: string;
  candidates?: TrackCandidate[];
  lastQueryUsed?: string;
  durationSecs?: number;
  bitrateKbps?: number;
  sampleRateHz?: number;
  bitDepth?: number;
}

export interface ScanResult {
  tracks: AudioTrackItem[];
  skippedCount: number;
  scannedFolders: string[];
}

export interface ExistingTrackTags {
  title?: string;
  artist?: string;
  albumArtist?: string;
  album?: string;
  year?: number;
  genre?: string;
  trackNumber?: number;
  trackTotal?: number;
  discNumber?: number;
  discTotal?: number;
  isCompilation?: boolean;
  lyrics?: string;
  syncedLyrics?: string;
  tagCount: number;
  hasDirtyTags: boolean;
  embeddedArtworkPath?: string;
  bpm?: number;
  initialKey?: string;
  durationSecs?: number;
}

export type LookupStatus = "matched" | "protected_version" | "not_found";

export interface TrackCandidate {
  title: string;
  artist: string;
  albumArtist: string;
  album: string;
  trackNumber?: number;
  trackTotal?: number;
  discNumber?: number;
  discTotal?: number;
  year?: number;
  genre?: string;
  artworkUrl?: string;
  isCompilation: boolean;
  storefront: string;
  confidenceScore: number;
  source?: MetadataSource;
  platform?: string;
  durationSecs?: number;
  bpm?: number;
  releaseType?: ReleaseType;
  albumId?: string;
}

export interface AlbumTracklistResult {
  album: string;
  albumArtist: string;
  year?: number;
  genre?: string;
  artworkUrl?: string;
  source: MetadataSource;
  tracks: TrackCandidate[];
}

export type QuickSearchSource =
  | "auto"
  | "apple_music"
  | "deezer"
  | "youtube"
  | "soundcloud"
  | "music_brainz"
  | "discogs";

export interface ArtworkCandidate {
  artworkUrl: string;
  previewUrl: string;
  title: string;
  artist: string;
  album: string;
  year?: number;
  storefront: string;
}

export interface ApiKeysSettings {
  geniusApiKey: string;
  hasGeniusApiKey: boolean;
  discogsToken: string;
  hasDiscogsToken: boolean;
  envFilePath: string;
  storageBackend?: string;
}

export interface MetadataLookupResult {
  status: LookupStatus;
  queryUsed: string;
  storefront?: string;
  metadata?: TrackMetadata;
  candidates?: TrackCandidate[];
  reason?: string;
  detectedKeyword?: string;
}

export interface BatchTrackInput {
  id: string;
  sourcePath: string;
  cachedMetadata?: TrackMetadata;
  localArtworkPath?: string;
  durationSecs?: number;
}

export interface PipelineProgressEvent {
  trackId: string;
  currentIndex: number;
  totalTracks: number;
  percent: number;
  currentFileName: string;
  trackStatus: TrackStatus;
  metadata?: TrackMetadata;
  exportedPath?: string;
  localArtworkPath?: string;
  embeddedArtworkPath?: string;
  reviewReason?: string;
  queryUsed?: string;
  candidates?: TrackCandidate[];
}

export interface ManualExportInput {
  sourcePath: string;
  exportMode: ExportMode;
  formatMode?: ExportFormatMode;
  hardwareProfile?: HardwareProfile;
  normalizationMode?: AudioNormalizationMode;
  keyFormat?: KeyFormat;
  exportDir?: string;
  title: string;
  artist: string;
  albumArtist?: string;
  album?: string;
  year?: number;
  genre?: string;
  bpm?: number;
  initialKey?: string;
  trackNumber?: number;
  trackTotal?: number;
  discNumber?: number;
  discTotal?: number;
  isCompilation?: boolean;
  artworkUrl?: string;
  localArtworkPath?: string;
  source?: MetadataSource;
  lyrics?: string;
  syncedLyrics?: string;
}

export interface ManualExportResult {
  metadata: TrackMetadata;
  exportedPath: string;
}

export interface BatchSummary {
  total: number;
  completedCount: number;
  needsReviewCount: number;
  failedCount: number;
  exportDirectory: string;
  interruptedByNetwork?: boolean;
  networkErrorMessage?: string;
  remainingCount?: number;
  lastExportedPath?: string;
}

export interface ArtworkExtractInput {
  id: string;
  sourcePath: string;
}

export interface TrackEmbeddedArtwork {
  trackId: string;
  embeddedArtworkPath: string;
}

export interface SessionCache {
  version: number;
  updatedAtMs: number;
  exportMode: ExportMode;
  exportDir?: string;
  tracks: AudioTrackItem[];
}

export interface SessionCacheSummary {
  hasSession: boolean;
  isUnfinished: boolean;
  updatedAtMs: number;
  exportMode: ExportMode;
  totalTracks: number;
  exportedCount: number;
  identifiedCount: number;
  needsReviewCount: number;
  remainingCount: number;
  cacheFilePath: string;
}

export interface DuplicateGroup {
  groupKey: string;
  displayLabel: string;
  matchReason: string;
  trackIds: string[];
  recommendedTrackId?: string;
  isTie?: boolean;
}

export interface NetworkInterruptionState {
  action: "lookup" | "export";
  errorMessage: string;
  remainingCount: number;
  readyToExportCount: number;
  exportedCount: number;
}

export interface QueueStats {
  totalCount: number;
  pendingCount: number;
  identifiedCount: number;
  exportedCount: number;
  needsReviewCount: number;
  failedCount: number;
  processingCount: number;
  identifiableCount: number;
  exportableCount: number;
  isReexportMode: boolean;
}

export interface PipelineConfig {
  exportMode: ExportMode;
  formatMode: ExportFormatMode;
  hardwareProfile: HardwareProfile;
  outputDirectory: string;
}

export interface HealthStatus {
  appName: string;
  version: string;
  status: string;
}

export interface FfmpegStatus {
  available: boolean;
  version?: string;
  binaryPath?: string;
}

export type DependencySource = "managed" | "system" | "missing";

export type DependencyTool = "ffmpeg" | "yt-dlp";

export interface BinaryDependencyStatus {
  name: string;
  available: boolean;
  source: DependencySource;
  version?: string;
  binaryPath?: string;
}

export interface RuntimeDependenciesStatus {
  platform: string;
  ffmpeg: BinaryDependencyStatus;
  ytdlp: BinaryDependencyStatus;
  allAvailable: boolean;
  installCommand?: string;
}

export interface DependencyProgressEvent {
  tool: DependencyTool;
  stage: "downloading" | "verifying" | "extracting" | "completed" | "error";
  percent: number;
  message: string;
}

export interface DependencyUpdateInfo {
  tool: DependencyTool;
  installedVersion?: string;
  latestVersion?: string;
  updateAvailable: boolean;
}

export interface RuntimeDependencyUpdates {
  ffmpeg: DependencyUpdateInfo;
  ytdlp: DependencyUpdateInfo;
}

export interface PlaylistTrackRef {
  id: string;
  filePath: string;
  title: string;
  artist: string;
  album: string;
  durationSecs?: number;
  format: string;
  bpm?: number;
  initialKey?: string;
  artworkUrl?: string;
  localArtworkPath?: string;
  embeddedArtworkPath?: string;
}

export interface PlaylistTrackInput {
  filePath: string;
  title: string;
  artist: string;
  album: string;
  durationSecs?: number;
  format: string;
  bpm?: number;
  initialKey?: string;
  artworkUrl?: string;
  localArtworkPath?: string;
  embeddedArtworkPath?: string;
}

export interface Playlist {
  id: string;
  name: string;
  description?: string;
  coverPath?: string;
  order: number;
  createdAt: number;
  updatedAt: number;
  tracks: PlaylistTrackRef[];
}

export type M3u8TargetMode = "itunes_music" | "psp_relative";

export interface M3u8ExportResult {
  exportedFiles: string[];
  outputDirectory: string;
  trackCount: number;
  mode: M3u8TargetMode;
}

export type LibraryIndexFormat = "json" | "csv";

export interface LibraryIndexExportResult {
  filePath: string;
  format: LibraryIndexFormat;
  entryCount: number;
}

export interface McpClientInfo {
  sessionId: string;
  name: string;
  version?: string;
  connectedAt: number;
  lastSeenAt: number;
}

export interface McpServerStatus {
  active: boolean;
  port?: number;
  url?: string;
  clients: McpClientInfo[];
  indexedTrackCount: number;
  configSnippet: string;
  standardConfigSnippet?: string;
}

export interface PlaylistsUpdatedEvent {
  reason: string;
  playlistId: string;
}

export type AiProvider = "lm_studio" | "openai" | "openrouter" | "custom_openai";

export interface AiConfig {
  provider: AiProvider;
  baseUrl: string;
  model: string;
  maxTracksContext: number;
}

export interface AiConnectionTestResult {
  ok: boolean;
  latencyMs: number;
  models: string[];
  message: string;
}

export interface AiProposedTrack {
  indexId: number;
  filePath: string;
  title: string;
  artist: string;
  album: string;
  genre?: string;
  year?: number;
  durationSecs?: number;
  format: string;
  bpm?: number;
  initialKey?: string;
  artworkUrl?: string;
  localArtworkPath?: string;
  embeddedArtworkPath?: string;
}

export interface AiPlaylistProposal {
  name: string;
  description: string;
  reasoning: string;
  tracks: AiProposedTrack[];
  trackIds: number[];
  rejectedIds: number[];
  analyzedTrackCount: number;
  totalLibraryCount: number;
  contextTruncated: boolean;
  modelUsed: string;
  provider: AiProvider;
}
