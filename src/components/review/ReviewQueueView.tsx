import { useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  ArrowLeft,
  Check,
  CheckCircle2,
  ChevronDown,
  Disc3,
  ImagePlus,
  Link2,
  ListChecks,
  ListFilter,
  Loader2,
  Music,
  Search,
  ShieldAlert,
  Sparkles,
  Trash2,
  Upload,
  Wand2,
  X,
} from "lucide-react";
import {
  detectTrackKey,
  exportManualTrack,
  fetchAlbumTracklist,
  getApiKeysSettings,
  isTauriEnvironment,
  openArtworkFileDialog,
  readTrackTags,
  searchArtworkCandidates,
  searchTrackCandidates,
  toLocalAssetUrl,
} from "../../services/tauriBridge";
import type {
  AlbumTracklistResult,
  ArtworkCandidate,
  AudioNormalizationMode,
  AudioTrackItem,
  ExistingTrackTags,
  ExportFormatMode,
  ExportMode,
  HardwareProfile,
  KeyFormat,
  ManualExportResult,
  QuickSearchSource,
  ReleaseType,
  TrackCandidate,
  TrackMetadata,
} from "../../types/track";
import { useI18n, useOnLanguageChange } from "../../hooks/useI18n";
import { localizeBackendMessage, type TranslationKey } from "../../i18n";
import { formatDuration, formatFileSize } from "../../utils/format";
import { formatKeyBadge, formatKeyPrimary } from "../../utils/musicalKey";
import { LocalAudioPlayer } from "./LocalAudioPlayer";

interface ReviewQueueViewProps {
  reviewTracks: AudioTrackItem[];
  selectedTrackId: string | null;
  onSelectTrack: (id: string) => void;
  exportMode: ExportMode;
  formatMode: ExportFormatMode;
  hardwareProfile: HardwareProfile;
  normalizationMode?: AudioNormalizationMode;
  keyFormat?: KeyFormat;
  proDjMode?: boolean;
  exportDir?: string | null;
  onTrackValidated: (
    trackId: string,
    metadata: TrackMetadata,
    localArtworkPath?: string,
    nextTrackId?: string,
  ) => void;
  onTrackResolved: (
    trackId: string,
    result: ManualExportResult,
    localArtworkPath?: string,
    nextTrackId?: string,
  ) => void;
  onBackToLibrary: () => void;
}

interface ManualFormState {
  title: string;
  artist: string;
  albumArtist: string;
  album: string;
  year: string;
  genre: string;
  trackNumber: string;
  discNumber: string;
  bpm: string;
  initialKey: string;
  artworkUrl: string;
  localArtworkPath: string;
}

const PROTECTED_KEYWORD_LABELS: ReadonlyArray<[RegExp, string]> = [
  [/\bsped\s+up\b/i, "Sped Up"],
  [/\bslowed\b/i, "Slowed"],
  [/\breverb\b/i, "Reverb"],
  [/\bnightcore\b/i, "Nightcore"],
  [/\binstrumental\b/i, "Instrumental"],
  [/\bacoustic\b/i, "Acoustic"],
  [/\bchopped\b/i, "Chopped"],
  [/\bmashup\b/i, "Mashup"],
  [/\bremix\b/i, "Remix"],
  [/\blive\b/i, "Live"],
];

const MUSICAL_QUALIFIERS = new Set([
  "pt",
  "part",
  "vol",
  "v",
  "ver",
  "version",
  "no",
  "n",
  "cd",
  "disc",
  "disk",
  "act",
  "chapter",
  "remix",
  "mix",
  "edit",
  "ep",
]);

function detectProtectedKeywordLabel(input: string): string | null {
  for (const [pattern, label] of PROTECTED_KEYWORD_LABELS) {
    if (pattern.test(input)) {
      return label;
    }
  }
  return null;
}

function stripExtensionAndDuplicateSuffix(raw: string): string {
  let current = raw
    .trim()
    .replace(/\.(?:mp3|m4a|aac|flac|wav)$/i, "")
    .trimEnd();

  for (let i = 0; i < 4; i += 1) {
    const prev = current;

    const copyMatch = current.match(
      /\s*(?:[-–—]\s*)?(?:copy|copie)(?:\s*\d{1,2})?\s*$/i,
    );
    if (copyMatch && copyMatch.index !== undefined) {
      const candidate = current.slice(0, copyMatch.index).trimEnd();
      if (candidate) current = candidate;
    } else {
      const parenMatch = current.match(/\s*\(\d{1,2}\)\s*$/);
      if (parenMatch && parenMatch.index !== undefined) {
        const candidate = current.slice(0, parenMatch.index).trimEnd();
        if (candidate) current = candidate;
      } else {
        const dblMatch = current.match(/__+\d{1,2}\s*$/);
        if (dblMatch && dblMatch.index !== undefined) {
          const candidate = current.slice(0, dblMatch.index).trimEnd();
          if (candidate) current = candidate;
        } else {
          const singleMatch = current.match(/_\d{1,2}\s*$/);
          if (singleMatch && singleMatch.index !== undefined) {
            const prefix = current.slice(0, singleMatch.index).trimEnd();
            const lastWord = (prefix.split(/[\s_\-/([]+/).pop() ?? "")
              .replace(/\.+$/, "")
              .toLowerCase();
            if (prefix && !MUSICAL_QUALIFIERS.has(lastWord)) {
              current = prefix;
            }
          }
        }
      }
    }

    if (current === prev) break;
  }

  return current
    .replace(
      /[\(\[](?:exclus?|unreleased|tiktok|prod\.?(?:\s+by)?\s+[^\)\]]+)[\)\]]/gi,
      " ",
    )
    .replace(/_/g, " ")
    .replace(/^\s*[!¡]*\s*(?:unreleased|exclus?)\s*(?:[-–—:]\s*|\s+)/i, "")
    .replace(/^\s*(?:\d{1,2}\s*[-.]\s*)?\d{1,3}\s*[-._)\]]*\s*/, "")
    .replace(/\s+/g, " ")
    .trim();
}

function buildEnrichedQuickQuery(
  fileName: string,
  artist?: string,
  albumArtist?: string,
  title?: string,
): string {
  const cleanArtist = (artist?.trim() || albumArtist?.trim() || "").replace(
    /\s+/g,
    " ",
  );
  const cleanTitle = title?.trim()
    ? stripExtensionAndDuplicateSuffix(title)
    : stripExtensionAndDuplicateSuffix(fileName);

  if (cleanArtist && cleanTitle) {
    if (cleanTitle.toLowerCase().includes(cleanArtist.toLowerCase())) {
      return cleanTitle;
    }
    return `${cleanArtist} ${cleanTitle}`.replace(/\s+/g, " ").trim();
  }

  return cleanTitle || stripExtensionAndDuplicateSuffix(fileName);
}

function emptyFormForTrack(track: AudioTrackItem): ManualFormState {
  const cleaned = stripExtensionAndDuplicateSuffix(track.fileName);
  const sepIdx = cleaned.indexOf(" - ");
  const artist = sepIdx > 0 ? cleaned.slice(0, sepIdx).trim() : "";
  const title = sepIdx > 0 ? cleaned.slice(sepIdx + 3).trim() : cleaned;

  return {
    title,
    artist,
    albumArtist: artist,
    album: "",
    year: "",
    genre: "",
    trackNumber: "",
    discNumber: "",
    bpm: "",
    initialKey: "",
    artworkUrl: "",
    localArtworkPath: "",
  };
}

function parseOptionalInt(value: string): number | undefined {
  const trimmed = value.trim();
  if (!trimmed) return undefined;
  const parsed = Number.parseInt(trimmed, 10);
  return Number.isFinite(parsed) && parsed > 0 ? parsed : undefined;
}

type TranslateFn = (
  key: TranslationKey,
  params?: Record<string, string | number>,
) => string;

function getTrackStatusInfo(
  track: AudioTrackItem,
  t: TranslateFn,
): {
  label: string;
  badgeClass: string;
} {
  if (track.status === "completed" && track.exportedPath) {
    return { label: t("tracks.status.exported"), badgeClass: "badge-success" };
  }
  if (track.status === "completed") {
    return {
      label: t("tracks.status.identified"),
      badgeClass: "badge-success",
    };
  }
  if (track.status === "failed") {
    return { label: t("tracks.status.failed"), badgeClass: "badge-danger" };
  }
  if (track.status === "needs_review") {
    return {
      label: t("tracks.status.needsReview"),
      badgeClass: "badge-warning",
    };
  }
  return {
    label: t("tracks.status.pending"),
    badgeClass:
      "border-[var(--content-border)] bg-[var(--content-card-bg)] text-secondary",
  };
}

interface PreservedMetadataExtras {
  trackNumber?: number;
  trackTotal?: number;
  discNumber?: number;
  discTotal?: number;
  isCompilation?: boolean;
  lyrics?: string;
  syncedLyrics?: string;
  bpm?: number;
  initialKey?: string;
}

interface CandidateDivergence {
  titleMismatch?: {
    source: string;
    candidate: string;
  };
  durationMismatch?: {
    sourceSecs: number;
    candidateSecs: number;
    deltaSecs: number;
  };
}

function normalizeSearchFold(raw: string): string {
  return raw
    .normalize("NFD")
    .replace(/[\u0300-\u036f]/g, "")
    .toLowerCase()
    .trim();
}

function normalizeTitleTokens(raw: string): { text: string; tokens: string[] } {
  const withoutFeat = raw
    .replace(/(?:\s*[\(\[]\s*|\s+)(?:feat\.?|ft\.?|featuring)\s+[^\)\]]+[\)\]]?/gi, " ")
    .replace(/\s*[\(\[]\s*(?:remastered|deluxe|bonus track|explicit|clean|radio edit|album version|original mix)[^\)\]]*[\)\]]/gi, " ");
  const text = normalizeSearchFold(withoutFeat)
    .replace(/[^a-z0-9]+/g, " ")
    .trim();
  const tokens = text
    .split(/\s+/)
    .filter((tok) => tok.length >= 2);
  return { text, tokens };
}

function extractSourceTitleForComparison(
  track: AudioTrackItem,
  localTags: ExistingTrackTags | null,
): string {
  if (track.metadata?.title?.trim()) {
    return track.metadata.title.trim();
  }
  if (localTags?.title && isValidLocalTagValue(localTags.title)) {
    return localTags.title.trim();
  }
  const cleaned = stripExtensionAndDuplicateSuffix(track.fileName);
  const sepIdx = cleaned.indexOf(" - ");
  return sepIdx > 0 ? cleaned.slice(sepIdx + 3).trim() : cleaned;
}

function computeCandidateDivergence(
  track: AudioTrackItem,
  localTags: ExistingTrackTags | null,
  candidate: TrackCandidate,
): CandidateDivergence | null {
  const sourceTitle = extractSourceTitleForComparison(track, localTags);
  const srcNorm = normalizeTitleTokens(sourceTitle);
  const candNorm = normalizeTitleTokens(candidate.title);

  let titleMismatch: CandidateDivergence["titleMismatch"];
  if (srcNorm.text.length >= 2 && candNorm.text.length >= 2) {
    const directlyContains =
      srcNorm.text.includes(candNorm.text) || candNorm.text.includes(srcNorm.text);
    if (!directlyContains) {
      const srcSet = new Set(srcNorm.tokens);
      const matched = candNorm.tokens.filter((tok) => srcSet.has(tok)).length;
      const denom = Math.max(1, Math.min(srcNorm.tokens.length, candNorm.tokens.length));
      const overlap = matched / denom;
      if (overlap < 0.34) {
        titleMismatch = {
          source: sourceTitle,
          candidate: candidate.title,
        };
      }
    }
  }

  let durationMismatch: CandidateDivergence["durationMismatch"];
  const sourceSecs = track.durationSecs ?? localTags?.durationSecs;
  const candidateSecs = candidate.durationSecs;
  if (
    typeof sourceSecs === "number" &&
    sourceSecs > 0 &&
    typeof candidateSecs === "number" &&
    candidateSecs > 0
  ) {
    const deltaSecs = Math.abs(sourceSecs - candidateSecs);
    if (deltaSecs >= 20) {
      durationMismatch = { sourceSecs, candidateSecs, deltaSecs };
    }
  }

  if (!titleMismatch && !durationMismatch) {
    return null;
  }
  return { titleMismatch, durationMismatch };
}

function canViewCandidateAlbum(cand: TrackCandidate): boolean {
  if (!cand.album || !cand.album.trim()) return false;
  return (
    Boolean(cand.albumId) ||
    cand.source === "deezer" ||
    cand.source === "apple_music" ||
    cand.source === "music_brainz"
  );
}

function getHumanReviewNotice(
  track: AudioTrackItem,
  t: TranslateFn,
): string | null {
  if (track.status === "completed") return null;
  if (track.status === "failed") {
    return t("review.noticeFailed");
  }
  if (track.status === "needs_review") {
    if (track.candidates && track.candidates.length > 0) {
      return track.hasProtectedKeyword
        ? t("review.noticeProtectedCandidates")
        : t("review.noticeCandidates");
    }
    return track.hasProtectedKeyword
      ? t("review.noticeProtected")
      : t("review.noticeDefault");
  }
  return null;
}

function candidateToMetadata(
  candidate: TrackCandidate,
  existing?: TrackMetadata,
  extras?: PreservedMetadataExtras,
  formFallback?: { trackNumber?: number; discNumber?: number },
): TrackMetadata {
  return {
    title: candidate.title || existing?.title || "",
    artist: candidate.artist || existing?.artist || "",
    albumArtist:
      candidate.albumArtist ||
      candidate.artist ||
      existing?.albumArtist ||
      existing?.artist ||
      "",
    album: candidate.album || existing?.album || candidate.title || "",
    trackNumber:
      candidate.trackNumber ??
      existing?.trackNumber ??
      extras?.trackNumber ??
      formFallback?.trackNumber,
    trackTotal: candidate.trackTotal ?? existing?.trackTotal ?? extras?.trackTotal,
    discNumber:
      candidate.discNumber ??
      existing?.discNumber ??
      extras?.discNumber ??
      formFallback?.discNumber,
    discTotal: candidate.discTotal ?? existing?.discTotal ?? extras?.discTotal,
    year: candidate.year ?? existing?.year,
    genre: candidate.genre || existing?.genre,
    artworkUrl: candidate.artworkUrl || existing?.artworkUrl,
    isCompilation: Boolean(candidate.isCompilation),
    source: candidate.source ?? "apple_music",
    bpm: candidate.bpm ?? existing?.bpm ?? extras?.bpm,
    initialKey: existing?.initialKey ?? extras?.initialKey,
    lyrics: existing?.lyrics ?? extras?.lyrics,
    syncedLyrics: existing?.syncedLyrics ?? extras?.syncedLyrics,
  };
}

const PLACEHOLDER_TAG_VALUES = new Set([
  "unknown",
  "unknown artist",
  "artiste inconnu",
  "unknown album",
  "album inconnu",
  "inconnu",
  "untitled",
]);

const GARBAGE_GENRE_VALUES = new Set([
  "genre inconnu",
  "unknown genre",
  "unknown",
  "inconnu",
  "none",
  "null",
  "n/a",
  "other",
  "autre",
  "genre",
  "255",
]);

function cleanLocalGenre(raw?: string): string | undefined {
  const trimmed = raw?.normalize("NFC").trim();
  if (!trimmed) return undefined;
  const lower = trimmed.toLowerCase();
  if (GARBAGE_GENRE_VALUES.has(lower) || /^\(?\d+\)?$/.test(lower)) {
    return undefined;
  }
  return trimmed;
}

function isValidLocalTagValue(raw?: string): boolean {
  const trimmed = raw?.normalize("NFC").trim();
  if (!trimmed) return false;
  return !PLACEHOLDER_TAG_VALUES.has(trimmed.toLowerCase());
}

function extractPrimaryAlbumArtist(
  albumArtist?: string,
  artist?: string,
  isCompilation?: boolean,
): string {
  if (isCompilation) return "Various Artists";
  const base = (
    (albumArtist && isValidLocalTagValue(albumArtist) ? albumArtist : artist) ??
    ""
  )
    .normalize("NFC")
    .trim();
  if (!base) return "";
  if (/^various\s*artists$/i.test(base)) return "Various Artists";
  const withoutFeat = base.replace(
    /\s*(?:[\(\[]\s*)?(?:feat\.?|ft\.?|featuring|with)\s+.+$/i,
    "",
  );
  for (const sep of [", ", " & ", " x ", " X ", " / "]) {
    const idx = withoutFeat.indexOf(sep);
    if (idx > 0) {
      return withoutFeat.slice(0, idx).trim();
    }
  }
  return withoutFeat.trim();
}

function inferCandidateReleaseType(cand: TrackCandidate): ReleaseType | null {
  if (cand.releaseType && cand.releaseType !== "unknown") {
    return cand.releaseType;
  }
  const albumLower = (cand.album || "").toLowerCase();
  if (cand.isCompilation) return "compilation";
  if (albumLower.endsWith(" - single") || albumLower.endsWith("(single)")) {
    return "single";
  }
  if (albumLower.endsWith(" - ep") || albumLower.endsWith("(ep)")) {
    return "ep";
  }
  if (cand.trackTotal === 1) return "single";
  if (cand.album && cand.source && cand.source !== "yt_dlp") {
    return "album";
  }
  return null;
}

function getReleaseTypeBadge(
  cand: TrackCandidate,
  t: TranslateFn,
): { label: string; className: string } | null {
  const rt = inferCandidateReleaseType(cand);
  if (!rt || rt === "unknown") return null;
  switch (rt) {
    case "album":
      return { label: t("review.releaseType.album"), className: "badge-success" };
    case "single":
      return { label: t("review.releaseType.single"), className: "badge-warning" };
    case "ep":
      return { label: t("review.releaseType.ep"), className: "badge-info" };
    case "compilation":
      return {
        label: t("review.releaseType.compilation"),
        className: "badge-danger",
      };
    case "soundtrack":
      return {
        label: t("review.releaseType.soundtrack"),
        className: "badge-success",
      };
    case "live":
      return { label: t("review.releaseType.live"), className: "badge-info" };
    default:
      return null;
  }
}

const QUICK_SEARCH_SOURCES: { id: QuickSearchSource; label: string }[] = [
  { id: "auto", label: "Auto" },
  { id: "deezer", label: "Deezer" },
  { id: "apple_music", label: "Apple Music" },
  { id: "youtube", label: "YouTube" },
  { id: "soundcloud", label: "SoundCloud" },
  { id: "music_brainz", label: "MusicBrainz" },
  { id: "discogs", label: "Discogs" },
];

export function ReviewQueueView({
  reviewTracks,
  selectedTrackId,
  onSelectTrack,
  exportMode,
  formatMode,
  hardwareProfile,
  normalizationMode = "off",
  keyFormat = "camelot",
  proDjMode = false,
  exportDir,
  onTrackValidated,
  onTrackResolved,
  onBackToLibrary,
}: ReviewQueueViewProps) {
  const { language, t, tp } = useI18n();

  const activeTrack = useMemo(() => {
    if (reviewTracks.length === 0) return null;
    return (
      reviewTracks.find((t) => t.id === selectedTrackId) ?? reviewTracks[0]
    );
  }, [reviewTracks, selectedTrackId]);

  const [quickQuery, setQuickQuery] = useState("");
  const [queueFilter, setQueueFilter] = useState("");
  const [searchSource, setSearchSource] = useState<QuickSearchSource>("auto");
  const [sourceMenuOpen, setSourceMenuOpen] = useState(false);
  const [hasDiscogsToken, setHasDiscogsToken] = useState(false);
  const [suggestionsState, setSuggestionsState] = useState<{
    trackId: string | null;
    items: TrackCandidate[];
  }>({ trackId: null, items: [] });
  const [isSearching, setIsSearching] = useState(false);
  const [exportingKey, setExportingKey] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [pendingDivergence, setPendingDivergence] = useState<{
    trackId: string;
    candidate: TrackCandidate;
    mode: "validate" | "export";
    idx: number;
    divergence: CandidateDivergence;
  } | null>(null);
  const [albumModal, setAlbumModal] = useState<{
    open: boolean;
    loading: boolean;
    error: string | null;
    data: AlbumTracklistResult | null;
    filter: string;
    requestAlbum: string;
    requestArtist: string;
  }>({
    open: false,
    loading: false,
    error: null,
    data: null,
    filter: "",
    requestAlbum: "",
    requestArtist: "",
  });
  const [protectedLabel, setProtectedLabel] = useState<string | null>(null);
  const [isFormHighlighted, setIsFormHighlighted] = useState(false);
  const [showArtworkPicker, setShowArtworkPicker] = useState(false);
  const [artworkQuery, setArtworkQuery] = useState("");
  const [artworkResults, setArtworkResults] = useState<ArtworkCandidate[]>([]);
  const [isSearchingArtwork, setIsSearchingArtwork] = useState(false);
  const [artworkPickerError, setArtworkPickerError] = useState<string | null>(
    null,
  );
  const [directArtworkUrl, setDirectArtworkUrl] = useState("");
  const [isApplyingArtworkUrl, setIsApplyingArtworkUrl] = useState(false);
  const [directUrlError, setDirectUrlError] = useState<string | null>(null);
  useOnLanguageChange(() => {
    setActionError(null);
    setArtworkPickerError(null);
    setDirectUrlError(null);
  });
  const [previewLoadError, setPreviewLoadError] = useState(false);
  const [isDetectingKey, setIsDetectingKey] = useState(false);
  const [localTagsSnapshot, setLocalTagsSnapshot] =
    useState<ExistingTrackTags | null>(null);
  const [form, setForm] = useState<ManualFormState>({
    title: "",
    artist: "",
    albumArtist: "",
    album: "",
    year: "",
    genre: "",
    trackNumber: "",
    discNumber: "",
    bpm: "",
    initialKey: "",
    artworkUrl: "",
    localArtworkPath: "",
  });

  const quickQueryDirtyRef = useRef(false);
  const preservedExtrasRef = useRef<PreservedMetadataExtras>({});
  const activeTrackIdRef = useRef<string | null>(null);
  activeTrackIdRef.current = activeTrack?.id ?? null;
  const searchReqIdRef = useRef(0);
  const albumReqIdRef = useRef(0);
  const queueItemRefs = useRef<Map<string, HTMLLIElement>>(new Map());
  const sourceMenuRef = useRef<HTMLDivElement | null>(null);
  const rightPaneRef = useRef<HTMLElement | null>(null);
  const manualFormRef = useRef<HTMLFormElement | null>(null);
  const titleInputRef = useRef<HTMLInputElement | null>(null);
  const highlightTimerRef = useRef<number | null>(null);
  const focusTimerRef = useRef<number | null>(null);

  // Suggestions liées strictement à activeTrack.id (évite tout état stale entre deux pistes)
  const suggestions = useMemo(() => {
    if (!activeTrack) return [];
    return suggestionsState.trackId === activeTrack.id
      ? suggestionsState.items
      : (activeTrack.candidates ?? []);
  }, [activeTrack, suggestionsState]);

  const filteredReviewTracks = useMemo(() => {
    const q = normalizeSearchFold(queueFilter);
    if (!q) return reviewTracks;
    return reviewTracks.filter((track) => {
      if (normalizeSearchFold(track.fileName).includes(q)) return true;
      if (normalizeSearchFold(track.extension).includes(q)) return true;
      if (track.metadata) {
        if (normalizeSearchFold(track.metadata.title).includes(q)) return true;
        if (normalizeSearchFold(track.metadata.artist).includes(q)) return true;
        if (normalizeSearchFold(track.metadata.album).includes(q)) return true;
      }
      return false;
    });
  }, [reviewTracks, queueFilter]);

  // Maintien du scroll dans la file gauche sur l'élément actif sans remonter en haut
  useEffect(() => {
    if (!activeTrack?.id) return;
    const itemEl = queueItemRefs.current.get(activeTrack.id);
    if (itemEl) {
      itemEl.scrollIntoView({ block: "nearest" });
    }
  }, [activeTrack?.id]);

  // Fermeture modale Voir l'album avec Échap
  useEffect(() => {
    if (!albumModal.open) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setAlbumModal((prev) => ({ ...prev, open: false }));
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [albumModal.open]);

  useEffect(() => {
    if (!isTauriEnvironment()) return;
    let active = true;
    getApiKeysSettings()
      .then((settings) => {
        if (active) setHasDiscogsToken(settings.hasDiscogsToken);
      })
      .catch(() => {
        // Ignore
      });
    return () => {
      active = false;
    };
  }, []);

  useEffect(() => {
    if (!sourceMenuOpen) return;
    const handlePointerDown = (event: MouseEvent) => {
      if (
        sourceMenuRef.current &&
        !sourceMenuRef.current.contains(event.target as Node)
      ) {
        setSourceMenuOpen(false);
      }
    };
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") setSourceMenuOpen(false);
    };
    window.addEventListener("mousedown", handlePointerDown);
    window.addEventListener("keydown", handleKeyDown);
    return () => {
      window.removeEventListener("mousedown", handlePointerDown);
      window.removeEventListener("keydown", handleKeyDown);
    };
  }, [sourceMenuOpen]);

  useEffect(() => {
    return () => {
      if (highlightTimerRef.current !== null) {
        window.clearTimeout(highlightTimerRef.current);
      }
      if (focusTimerRef.current !== null) {
        window.clearTimeout(focusTimerRef.current);
      }
    };
  }, []);

  useEffect(() => {
    if (!activeTrack) return;

    quickQueryDirtyRef.current = false;
    setIsFormHighlighted(false);
    setShowArtworkPicker(false);
    setArtworkQuery("");
    setArtworkResults([]);
    setArtworkPickerError(null);
    setDirectArtworkUrl("");
    setIsApplyingArtworkUrl(false);
    setDirectUrlError(null);
    setPreviewLoadError(false);
    setSuggestionsState({
      trackId: activeTrack.id,
      items: activeTrack.candidates ?? [],
    });
    setPendingDivergence(null);
    setAlbumModal((prev) => (prev.open ? { ...prev, open: false } : prev));
    setActionError(null);
    setLocalTagsSnapshot(null);
    setSearchSource("auto");
    setSourceMenuOpen(false);
    setProtectedLabel(detectProtectedKeywordLabel(activeTrack.fileName));
    rightPaneRef.current?.scrollTo({ top: 0, behavior: "instant" });

    // Si la piste possède déjà des métadonnées résolues (Identifié / Exporté),
    // pré-remplir directement depuis celles-ci sans écraser avec les anciens tags disque.
    if (activeTrack.metadata) {
      const existingMeta = activeTrack.metadata;
      preservedExtrasRef.current = {
        trackNumber: existingMeta.trackNumber,
        trackTotal: existingMeta.trackTotal,
        discNumber: existingMeta.discNumber,
        discTotal: existingMeta.discTotal,
        isCompilation: existingMeta.isCompilation,
        lyrics: existingMeta.lyrics,
        syncedLyrics: existingMeta.syncedLyrics,
        bpm: existingMeta.bpm,
        initialKey: existingMeta.initialKey,
      };
      const metaKeyword = detectProtectedKeywordLabel(existingMeta.title);
      if (metaKeyword) {
        setProtectedLabel((prev) => prev ?? metaKeyword);
      }

      const cleanTitle = existingMeta.title
        .replace(
          /(?:\s*[\(\[]\s*|\s+)(?:feat\.?|ft\.?|featuring)\s+[^\)\]]+[\)\]]?/gi,
          "",
        )
        .trim();
      const metaQuery = [existingMeta.artist, cleanTitle || existingMeta.title]
        .filter(Boolean)
        .join(" ")
        .replace(/\s+/g, " ")
        .trim();

      setQuickQuery(metaQuery);
      setForm({
        title: existingMeta.title,
        artist: existingMeta.artist,
        albumArtist: existingMeta.albumArtist || existingMeta.artist,
        album: existingMeta.album,
        year: existingMeta.year ? String(existingMeta.year) : "",
        genre: existingMeta.genre ?? "",
        trackNumber: existingMeta.trackNumber
          ? String(existingMeta.trackNumber)
          : "",
        discNumber: existingMeta.discNumber
          ? String(existingMeta.discNumber)
          : "",
        bpm: existingMeta.bpm ? String(existingMeta.bpm) : "",
        initialKey: existingMeta.initialKey ?? "",
        artworkUrl: existingMeta.artworkUrl ?? "",
        localArtworkPath: activeTrack.localArtworkPath ?? "",
      });
      return;
    }

    preservedExtrasRef.current = {};
    const initialClean = activeTrack.lastQueryUsed?.trim()
      ? stripExtensionAndDuplicateSuffix(activeTrack.lastQueryUsed)
      : stripExtensionAndDuplicateSuffix(activeTrack.fileName);

    setQuickQuery(initialClean);
    setForm(emptyFormForTrack(activeTrack));

    if (!isTauriEnvironment()) return;
    let cancelled = false;
    const targetPath = activeTrack.sourcePath;
    const fileName = activeTrack.fileName;

    readTrackTags(targetPath)
      .then((existing) => {
        if (cancelled) return;
        setLocalTagsSnapshot(existing);

        preservedExtrasRef.current = {
          trackNumber: existing.trackNumber,
          trackTotal: existing.trackTotal,
          discNumber: existing.discNumber,
          discTotal: existing.discTotal,
          isCompilation: existing.isCompilation,
          lyrics: existing.lyrics,
          syncedLyrics: existing.syncedLyrics,
          bpm: existing.bpm,
          initialKey: existing.initialKey,
        };

        const tagKeyword = existing.title
          ? detectProtectedKeywordLabel(existing.title)
          : null;
        if (tagKeyword) {
          setProtectedLabel((prev) => prev ?? tagKeyword);
        }

        if (!quickQueryDirtyRef.current) {
          const enriched = buildEnrichedQuickQuery(
            fileName,
            existing.artist,
            existing.albumArtist,
            existing.title,
          );
          if (enriched) {
            setQuickQuery(enriched);
          }
        }

        const rawAlbumArtist = existing.albumArtist?.trim() || "";
        const rawTitle = existing.title?.trim() || "";
        const validExistingAlbumArtist =
          rawAlbumArtist &&
          rawAlbumArtist.toLowerCase() !== rawTitle.toLowerCase()
            ? rawAlbumArtist
            : "";

        setForm((prev) => {
          const nextLocal =
            !prev.localArtworkPath &&
            !prev.artworkUrl &&
            existing.embeddedArtworkPath
              ? existing.embeddedArtworkPath
              : prev.localArtworkPath;
          return {
            ...prev,
            title: rawTitle || prev.title,
            artist: existing.artist?.trim() || prev.artist,
            albumArtist:
              validExistingAlbumArtist ||
              existing.artist?.trim() ||
              prev.albumArtist,
            album: existing.album?.trim() || prev.album,
            year: existing.year ? String(existing.year) : prev.year,
            genre: existing.genre?.trim() || prev.genre,
            trackNumber: existing.trackNumber
              ? String(existing.trackNumber)
              : prev.trackNumber,
            discNumber: existing.discNumber
              ? String(existing.discNumber)
              : prev.discNumber,
            bpm: existing.bpm ? String(existing.bpm) : prev.bpm,
            initialKey: existing.initialKey?.trim() || prev.initialKey,
            localArtworkPath: nextLocal,
          };
        });
      })
      .catch(() => {
        // Ignore read error when file has no readable tags
      });

    return () => {
      cancelled = true;
    };
  }, [activeTrack?.id]);

  if (reviewTracks.length === 0 || !activeTrack) {
    return (
      <section className="content-surface flex flex-1 flex-col items-center justify-center rounded-[24px] p-8 text-center">
        <div className="liquid-glass mb-5 flex h-16 w-16 items-center justify-center rounded-[20px]">
          <ListChecks
            className="relative z-10 h-7 w-7 text-sky-400"
            strokeWidth={1.85}
          />
        </div>
        <h3 className="text-[19px] font-semibold tracking-tight text-primary">
          {t("review.emptyTitle")}
        </h3>
        <p className="mt-2 max-w-md text-[13px] leading-relaxed text-secondary">
          {t("review.emptyDesc")}
        </p>
        <button
          type="button"
          onClick={onBackToLibrary}
          className="liquid-glass-pill mt-6 flex cursor-pointer items-center gap-2 rounded-full px-4 py-2 text-[12.5px] font-medium text-primary"
        >
          <ArrowLeft className="h-4 w-4 text-sky-400" />
          <span>{t("common.backToLibrary")}</span>
        </button>
      </section>
    );
  }

  const resolveNextVisibleTrackId = (resolvedTrackId: string): string | undefined => {
    const visibleIdx = filteredReviewTracks.findIndex(
      (item) => item.id === resolvedTrackId,
    );
    if (visibleIdx >= 0 && filteredReviewTracks.length > 1) {
      const remainingVisible = filteredReviewTracks.filter(
        (item) => item.id !== resolvedTrackId,
      );
      return remainingVisible[
        Math.min(visibleIdx, remainingVisible.length - 1)
      ]?.id;
    }
    return undefined;
  };

  const handleQuickSearch = async (e: React.FormEvent) => {
    e.preventDefault();
    const cleaned = quickQuery.trim();
    if (!cleaned || isSearching) return;
    if (!isTauriEnvironment()) {
      setActionError(t("review.desktopQuickSearchError"));
      return;
    }

    const searchTrackId = activeTrack.id;
    const reqId = ++searchReqIdRef.current;
    setActionError(null);
    setPendingDivergence(null);
    setIsSearching(true);
    try {
      const results = await searchTrackCandidates(searchSource, cleaned);
      if (
        activeTrackIdRef.current !== searchTrackId ||
        searchReqIdRef.current !== reqId
      ) {
        return;
      }
      setSuggestionsState({ trackId: searchTrackId, items: results });
      if (results.length === 0) {
        setActionError(t("review.noResults", { query: cleaned }));
      }
    } catch (err) {
      if (
        activeTrackIdRef.current !== searchTrackId ||
        searchReqIdRef.current !== reqId
      ) {
        return;
      }
      setActionError(
        err instanceof Error ? err.message : t("review.quickSearchError"),
      );
    } finally {
      if (searchReqIdRef.current === reqId) {
        setIsSearching(false);
      }
    }
  };

  const commitValidateCandidate = (
    candidate: TrackCandidate,
    expectedTrackId: string,
  ) => {
    if (activeTrackIdRef.current !== expectedTrackId) return;
    setActionError(null);
    setPendingDivergence(null);
    const merged = candidateToMetadata(
      candidate,
      activeTrack.metadata,
      preservedExtrasRef.current,
      {
        trackNumber: parseOptionalInt(form.trackNumber),
        discNumber: parseOptionalInt(form.discNumber),
      },
    );
    const fallbackLocalArtwork = merged.artworkUrl
      ? undefined
      : form.localArtworkPath || activeTrack.localArtworkPath;
    onTrackValidated(
      expectedTrackId,
      merged,
      fallbackLocalArtwork,
      resolveNextVisibleTrackId(expectedTrackId),
    );
  };

  const handleValidateCandidate = (
    candidate: TrackCandidate,
    idx: number,
    expectedTrackId: string,
    skipDivergenceCheck = false,
  ) => {
    if (activeTrackIdRef.current !== expectedTrackId) return;
    if (!skipDivergenceCheck) {
      const divergence = computeCandidateDivergence(
        activeTrack,
        localTagsSnapshot,
        candidate,
      );
      if (divergence) {
        setPendingDivergence({
          trackId: expectedTrackId,
          candidate,
          mode: "validate",
          idx,
          divergence,
        });
        return;
      }
    }
    commitValidateCandidate(candidate, expectedTrackId);
  };

  const commitApplyCandidate = async (
    candidate: TrackCandidate,
    idx: number,
    expectedTrackId: string,
  ) => {
    if (exportingKey || activeTrackIdRef.current !== expectedTrackId) return;
    if (!isTauriEnvironment()) {
      setActionError(t("review.desktopExportError"));
      return;
    }

    setActionError(null);
    setPendingDivergence(null);
    setExportingKey(`candidate-${idx}`);
    try {
      const merged = candidateToMetadata(
        candidate,
        activeTrack.metadata,
        preservedExtrasRef.current,
        {
          trackNumber: parseOptionalInt(form.trackNumber),
          discNumber: parseOptionalInt(form.discNumber),
        },
      );
      const fallbackLocalArtwork = merged.artworkUrl
        ? undefined
        : form.localArtworkPath || activeTrack.localArtworkPath;
      const result = await exportManualTrack({
        sourcePath: activeTrack.sourcePath,
        exportMode,
        formatMode,
        hardwareProfile,
        normalizationMode,
        keyFormat,
        exportDir: exportDir || undefined,
        title: merged.title,
        artist: merged.artist,
        albumArtist: merged.albumArtist,
        album: merged.album,
        year: merged.year,
        genre: merged.genre,
        bpm: merged.bpm,
        initialKey: merged.initialKey,
        trackNumber: merged.trackNumber,
        trackTotal: merged.trackTotal,
        discNumber: merged.discNumber,
        discTotal: merged.discTotal,
        isCompilation: merged.isCompilation,
        artworkUrl: merged.artworkUrl,
        localArtworkPath: fallbackLocalArtwork,
        lyrics: merged.lyrics,
        syncedLyrics: merged.syncedLyrics,
        source: merged.source ?? "apple_music",
      });
      onTrackResolved(
        expectedTrackId,
        result,
        fallbackLocalArtwork,
        resolveNextVisibleTrackId(expectedTrackId),
      );
    } catch (err) {
      setActionError(
        err instanceof Error ? err.message : t("review.applyCandidateError"),
      );
    } finally {
      setExportingKey(null);
    }
  };

  const handleApplyCandidate = async (
    candidate: TrackCandidate,
    idx: number,
    expectedTrackId: string,
    skipDivergenceCheck = false,
  ) => {
    if (exportingKey || activeTrackIdRef.current !== expectedTrackId) return;
    if (!skipDivergenceCheck) {
      const divergence = computeCandidateDivergence(
        activeTrack,
        localTagsSnapshot,
        candidate,
      );
      if (divergence) {
        setPendingDivergence({
          trackId: expectedTrackId,
          candidate,
          mode: "export",
          idx,
          divergence,
        });
        return;
      }
    }
    await commitApplyCandidate(candidate, idx, expectedTrackId);
  };

  const handleOpenAlbumModal = async (candidate: TrackCandidate) => {
    if (!isTauriEnvironment()) {
      setAlbumModal({
        open: true,
        loading: false,
        error: t("review.albumModalDesktopOnly"),
        data: null,
        filter: "",
        requestAlbum: candidate.album,
        requestArtist: candidate.albumArtist || candidate.artist,
      });
      return;
    }

    const reqId = ++albumReqIdRef.current;
    setAlbumModal({
      open: true,
      loading: true,
      error: null,
      data: null,
      filter: "",
      requestAlbum: candidate.album,
      requestArtist: candidate.albumArtist || candidate.artist,
    });

    try {
      const res = await fetchAlbumTracklist({
        source: candidate.source,
        albumId: candidate.albumId,
        album: candidate.album,
        artist: candidate.albumArtist || candidate.artist,
        storefront: candidate.storefront,
      });
      if (albumReqIdRef.current !== reqId) return;
      setAlbumModal((prev) => ({
        ...prev,
        loading: false,
        data: res,
        error: null,
      }));
    } catch (err) {
      if (albumReqIdRef.current !== reqId) return;
      const msg =
        err instanceof Error
          ? localizeBackendMessage(err.message, language)
          : typeof err === "string"
            ? localizeBackendMessage(err, language)
            : t("review.albumModalError");
      setAlbumModal((prev) => ({
        ...prev,
        loading: false,
        error: msg,
      }));
    }
  };

  const handlePrefillFromCandidate = (candidate: TrackCandidate) => {
    setActionError(null);

    let nextTitle = candidate.title;
    if (
      protectedLabel &&
      detectProtectedKeywordLabel(candidate.title)?.toLowerCase() !==
        protectedLabel.toLowerCase()
    ) {
      nextTitle = `${candidate.title} (${protectedLabel})`;
    }

    preservedExtrasRef.current = {
      ...preservedExtrasRef.current,
      trackTotal:
        candidate.trackTotal ?? preservedExtrasRef.current.trackTotal,
      discTotal: candidate.discTotal ?? preservedExtrasRef.current.discTotal,
      isCompilation: Boolean(candidate.isCompilation),
    };

    setPreviewLoadError(false);
    setForm((prev) => ({
      title: nextTitle || prev.title,
      artist: candidate.artist || prev.artist,
      albumArtist: candidate.albumArtist || candidate.artist || prev.albumArtist,
      album: candidate.album || prev.album,
      year: candidate.year ? String(candidate.year) : prev.year,
      genre: candidate.genre || prev.genre,
      trackNumber: candidate.trackNumber
        ? String(candidate.trackNumber)
        : prev.trackNumber,
      discNumber: candidate.discNumber
        ? String(candidate.discNumber)
        : prev.discNumber,
      bpm: candidate.bpm ? String(candidate.bpm) : prev.bpm,
      initialKey: prev.initialKey,
      artworkUrl: candidate.artworkUrl || prev.artworkUrl,
      localArtworkPath: candidate.artworkUrl ? "" : prev.localArtworkPath,
    }));

    if (highlightTimerRef.current !== null) {
      window.clearTimeout(highlightTimerRef.current);
    }
    if (focusTimerRef.current !== null) {
      window.clearTimeout(focusTimerRef.current);
    }

    setIsFormHighlighted(true);
    highlightTimerRef.current = window.setTimeout(() => {
      setIsFormHighlighted(false);
    }, 1200);

    manualFormRef.current?.scrollIntoView({
      behavior: "smooth",
      block: "start",
    });

    focusTimerRef.current = window.setTimeout(() => {
      const input = titleInputRef.current;
      if (input) {
        input.focus({ preventScroll: true });
        const len = input.value.length;
        input.setSelectionRange(len, len);
      }
    }, 100);
  };

  const handlePickLocalArtwork = async () => {
    if (!isTauriEnvironment()) return;
    try {
      const selected = await openArtworkFileDialog();
      if (selected) {
        setPreviewLoadError(false);
        setForm((prev) => ({ ...prev, localArtworkPath: selected }));
      }
    } catch (err) {
      setActionError(
        err instanceof Error ? err.message : t("review.imagePickerError"),
      );
    }
  };

  const handleApplyDirectArtworkUrl = async () => {
    const trimmed = directArtworkUrl.trim();
    if (!trimmed || isApplyingArtworkUrl) return;

    let parsed: URL;
    try {
      parsed = new URL(trimmed);
    } catch {
      setDirectUrlError(t("review.invalidUrl"));
      return;
    }

    if (parsed.protocol !== "https:" && parsed.protocol !== "http:") {
      setDirectUrlError(t("review.invalidUrlProtocol"));
      return;
    }

    setDirectUrlError(null);
    setIsApplyingArtworkUrl(true);
    try {
      await new Promise<void>((resolve, reject) => {
        const img = new Image();
        const timeoutId = window.setTimeout(() => {
          img.src = "";
          reject(new Error(t("review.imageTimeout")));
        }, 8000);
        img.onload = () => {
          window.clearTimeout(timeoutId);
          resolve();
        };
        img.onerror = () => {
          window.clearTimeout(timeoutId);
          reject(new Error(t("review.imageLoadError")));
        };
        img.src = parsed.toString();
      });

      setPreviewLoadError(false);
      setForm((prev) => ({
        ...prev,
        artworkUrl: parsed.toString(),
        localArtworkPath: "",
      }));
      setShowArtworkPicker(false);
    } catch (err) {
      setDirectUrlError(
        err instanceof Error ? err.message : t("review.imageUrlFallbackError"),
      );
    } finally {
      setIsApplyingArtworkUrl(false);
    }
  };

  const handleSearchArtworks = async (overrideQuery?: string) => {
    const cleaned = (overrideQuery ?? artworkQuery).trim();
    if (!cleaned || isSearchingArtwork) return;
    if (!isTauriEnvironment()) {
      setArtworkPickerError(t("review.desktopArtworkError"));
      return;
    }

    setArtworkPickerError(null);
    setIsSearchingArtwork(true);
    try {
      const covers = await searchArtworkCandidates(cleaned);
      setArtworkResults(covers);
      if (covers.length === 0) {
        setArtworkPickerError(t("review.noArtworks", { query: cleaned }));
      }
    } catch (err) {
      setArtworkPickerError(
        err instanceof Error ? err.message : t("review.artworkSearchError"),
      );
    } finally {
      setIsSearchingArtwork(false);
    }
  };

  const handleToggleArtworkPicker = () => {
    const nextOpen = !showArtworkPicker;
    setShowArtworkPicker(nextOpen);
    if (nextOpen) {
      const defaultQuery =
        [form.artist.trim(), form.title.trim()].filter(Boolean).join(" ") ||
        quickQuery.trim();
      setArtworkQuery(defaultQuery);
      setDirectArtworkUrl(form.artworkUrl || "");
      setDirectUrlError(null);
      setArtworkPickerError(null);
      if (
        artworkResults.length === 0 &&
        defaultQuery &&
        isTauriEnvironment()
      ) {
        void handleSearchArtworks(defaultQuery);
      }
    }
  };

  const handleManualValidate = () => {
    const title = form.title.trim();
    const artist = form.artist.trim();
    if (!title || !artist) {
      setActionError(t("review.titleArtistRequired"));
      return;
    }

    setActionError(null);
    const extras = preservedExtrasRef.current;
    const effectiveBpm = proDjMode
      ? parseOptionalInt(form.bpm)
      : (parseOptionalInt(form.bpm) ?? extras.bpm);
    const effectiveKey = proDjMode
      ? (formatKeyPrimary(form.initialKey, keyFormat) ??
        (form.initialKey.trim() || undefined))
      : (form.initialKey.trim() || extras.initialKey || undefined);

    const metadata: TrackMetadata = {
      title,
      artist,
      albumArtist: form.albumArtist.trim() || artist,
      album: form.album.trim() || title,
      year: parseOptionalInt(form.year),
      genre: form.genre.trim() || undefined,
      trackNumber: parseOptionalInt(form.trackNumber),
      trackTotal: extras.trackTotal,
      discNumber: parseOptionalInt(form.discNumber),
      discTotal: extras.discTotal,
      bpm: effectiveBpm,
      initialKey: effectiveKey,
      artworkUrl: form.localArtworkPath
        ? undefined
        : form.artworkUrl.trim() || undefined,
      isCompilation:
        (form.albumArtist.trim().toLowerCase() === "various artists" ||
          !form.albumArtist.trim()) &&
        Boolean(extras.isCompilation),
      lyrics: extras.lyrics,
      syncedLyrics: extras.syncedLyrics,
      source: "manual",
    };

    onTrackValidated(
      activeTrack.id,
      metadata,
      form.localArtworkPath || undefined,
      resolveNextVisibleTrackId(activeTrack.id),
    );
  };

  const handleManualExport = async (e: React.FormEvent) => {
    e.preventDefault();
    if (exportingKey) return;
    if (!isTauriEnvironment()) {
      setActionError(t("review.desktopExportError"));
      return;
    }

    const title = form.title.trim();
    const artist = form.artist.trim();
    if (!title || !artist) {
      setActionError(t("review.titleArtistRequired"));
      return;
    }

    setActionError(null);
    setExportingKey("manual");
    const extras = preservedExtrasRef.current;
    const effectiveBpm = proDjMode
      ? parseOptionalInt(form.bpm)
      : (parseOptionalInt(form.bpm) ?? extras.bpm);
    const effectiveKey = proDjMode
      ? form.initialKey.trim() || undefined
      : form.initialKey.trim() || extras.initialKey || undefined;

    try {
      const result = await exportManualTrack({
        sourcePath: activeTrack.sourcePath,
        exportMode,
        formatMode,
        hardwareProfile,
        normalizationMode,
        keyFormat,
        exportDir: exportDir || undefined,
        title,
        artist,
        albumArtist: form.albumArtist.trim() || artist,
        album: form.album.trim() || undefined,
        year: parseOptionalInt(form.year),
        genre: form.genre.trim() || undefined,
        bpm: effectiveBpm,
        initialKey: effectiveKey,
        trackNumber: parseOptionalInt(form.trackNumber),
        trackTotal: extras.trackTotal,
        discNumber: parseOptionalInt(form.discNumber),
        discTotal: extras.discTotal,
        isCompilation:
          (form.albumArtist.trim().toLowerCase() === "various artists" ||
            !form.albumArtist.trim()) &&
          Boolean(extras.isCompilation),
        artworkUrl: form.localArtworkPath
          ? undefined
          : form.artworkUrl.trim() || undefined,
        localArtworkPath: form.localArtworkPath || undefined,
        lyrics: extras.lyrics,
        syncedLyrics: extras.syncedLyrics,
        source: "manual",
      });
      onTrackResolved(
        activeTrack.id,
        result,
        form.localArtworkPath || undefined,
        resolveNextVisibleTrackId(activeTrack.id),
      );
    } catch (err) {
      setActionError(
        err instanceof Error ? err.message : t("review.saveExportError"),
      );
    } finally {
      setExportingKey(null);
    }
  };

  const handleDetectKey = async () => {
    if (!activeTrack || isDetectingKey || !isTauriEnvironment()) return;
    setActionError(null);
    setIsDetectingKey(true);
    try {
      const detected = await detectTrackKey(
        activeTrack.sourcePath,
        activeTrack.durationSecs,
      );
      if (detected) {
        setForm((prev) => ({
          ...prev,
          initialKey:
            keyFormat === "camelot" ? detected.camelot : detected.standard,
        }));
      } else {
        setActionError(t("review.keyNotDetected"));
      }
    } catch (err) {
      setActionError(
        err instanceof Error ? err.message : t("review.keyDetectError"),
      );
    } finally {
      setIsDetectingKey(false);
    }
  };

  const previewArtworkSrc = form.localArtworkPath
    ? toLocalAssetUrl(form.localArtworkPath)
    : form.artworkUrl || null;
  const activeStatus = getTrackStatusInfo(activeTrack, t);
  const humanNotice = getHumanReviewNotice(activeTrack, t);
  const onlyReviewTracks = reviewTracks.every(
    (track) => track.status === "needs_review" || track.status === "failed",
  );

  // Raccourci #86 : visible uniquement quand le fichier dispose déjà de métadonnées
  // et d'une pochette locales complètes (ex. Super Mario 64 - Cave Dungeon).
  const localArtworkAvailable =
    localTagsSnapshot?.embeddedArtworkPath ||
    activeTrack.embeddedArtworkPath ||
    activeTrack.localArtworkPath ||
    undefined;
  const canKeepLocalTags =
    activeTrack.status !== "completed" &&
    localTagsSnapshot !== null &&
    isValidLocalTagValue(localTagsSnapshot.title) &&
    isValidLocalTagValue(localTagsSnapshot.artist) &&
    isValidLocalTagValue(localTagsSnapshot.album) &&
    Boolean(localArtworkAvailable);

  const handleKeepLocalTags = () => {
    if (!localTagsSnapshot || !canKeepLocalTags) return;
    setActionError(null);
    const title = (localTagsSnapshot.title ?? "").normalize("NFC").trim();
    const artist = (localTagsSnapshot.artist ?? "").normalize("NFC").trim();
    const album = (localTagsSnapshot.album ?? "").normalize("NFC").trim();
    const albumArtist =
      extractPrimaryAlbumArtist(
        localTagsSnapshot.albumArtist,
        artist,
        localTagsSnapshot.isCompilation,
      ) || artist;

    const metadata: TrackMetadata = {
      title,
      artist,
      albumArtist,
      album,
      year: localTagsSnapshot.year,
      genre: cleanLocalGenre(localTagsSnapshot.genre),
      trackNumber: localTagsSnapshot.trackNumber,
      trackTotal: localTagsSnapshot.trackTotal,
      discNumber: localTagsSnapshot.discNumber,
      discTotal: localTagsSnapshot.discTotal,
      bpm: localTagsSnapshot.bpm,
      initialKey: localTagsSnapshot.initialKey,
      isCompilation: Boolean(localTagsSnapshot.isCompilation),
      lyrics: localTagsSnapshot.lyrics,
      syncedLyrics: localTagsSnapshot.syncedLyrics,
      source: "manual",
    };

    onTrackValidated(
      activeTrack.id,
      metadata,
      localArtworkAvailable,
      resolveNextVisibleTrackId(activeTrack.id),
    );
  };

  return (
    <div className="flex min-h-0 flex-1 gap-3.5">
      {/* Left Column: Compact queue of tracks to review/edit */}
      <aside className="content-surface flex w-60 shrink-0 flex-col overflow-hidden rounded-[24px]">
        <div className="shrink-0 border-b border-[var(--content-divider)] px-3.5 py-3">
          <div className="flex items-center justify-between gap-2">
            <h3 className="truncate text-[13px] font-semibold text-primary">
              {onlyReviewTracks
                ? tp(
                    "review.queueHeaderReview.one",
                    "review.queueHeaderReview.other",
                    reviewTracks.length,
                  )
                : tp(
                    "review.queueHeaderEdit.one",
                    "review.queueHeaderEdit.other",
                    reviewTracks.length,
                  )}
            </h3>
            <span className="numeric-tabular shrink-0 rounded-full border border-[var(--content-border)] bg-[var(--content-card-bg)] px-2 py-0.5 text-[10.5px] font-semibold text-secondary">
              {filteredReviewTracks.length} / {reviewTracks.length}
            </span>
          </div>

          <div className="mt-2 flex items-center gap-1.5 rounded-full border border-[var(--content-border)] bg-[var(--content-bg)] px-2.5 py-1.5 focus-within:border-sky-400/60 focus-within:ring-2 focus-within:ring-[var(--accent-primary)]/30">
            <ListFilter className="h-3.5 w-3.5 shrink-0 text-muted" />
            <input
              type="text"
              value={queueFilter}
              onChange={(e) => setQueueFilter(e.target.value)}
              placeholder={t("review.queueFilterPlaceholder")}
              aria-label={t("review.queueFilterAria")}
              className="min-w-0 flex-1 bg-transparent text-[11.5px] text-primary placeholder:text-muted focus:outline-none"
            />
            {queueFilter && (
              <button
                type="button"
                onClick={() => setQueueFilter("")}
                aria-label={t("review.queueFilterClearAria")}
                className="flex h-4 w-4 shrink-0 cursor-pointer items-center justify-center rounded-full text-muted hover:bg-white/10 hover:text-primary"
              >
                <X className="h-3 w-3" />
              </button>
            )}
          </div>
        </div>

        <ul className="custom-scrollbar flex min-h-0 flex-1 flex-col gap-1.5 overflow-y-auto p-2">
          {filteredReviewTracks.length === 0 ? (
            <li className="px-2.5 py-6 text-center text-[11.5px] text-muted">
              {t("review.queueFilterEmpty")}
            </li>
          ) : (
            filteredReviewTracks.map((track) => {
              const isSelected = track.id === activeTrack.id;
              const statusInfo = getTrackStatusInfo(track, t);
              return (
                <li
                  key={track.id}
                  ref={(el) => {
                    if (el) queueItemRefs.current.set(track.id, el);
                    else queueItemRefs.current.delete(track.id);
                  }}
                >
                  <button
                    type="button"
                    onClick={() => onSelectTrack(track.id)}
                    className={`flex w-full cursor-pointer items-start gap-2 rounded-[13px] p-2 text-left transition-all ${
                      isSelected
                        ? "liquid-glass-active"
                        : "border border-transparent hover:bg-[var(--content-card-hover)]"
                    }`}
                  >
                    <div
                      className={`mt-0.5 flex h-7 w-7 shrink-0 items-center justify-center rounded-[9px] border ${statusInfo.badgeClass}`}
                    >
                      {track.status === "failed" ? (
                        <AlertTriangle className="h-3.5 w-3.5" />
                      ) : track.status === "needs_review" ? (
                        <ShieldAlert className="h-3.5 w-3.5" />
                      ) : track.status === "completed" ? (
                        <Check className="h-3.5 w-3.5" />
                      ) : (
                        <Music className="h-3.5 w-3.5" />
                      )}
                    </div>
                    <div className="min-w-0 flex-1">
                      <p
                        className="truncate text-[12px] font-medium text-primary"
                        title={track.fileName}
                      >
                        {track.metadata
                          ? `${track.metadata.artist} — ${track.metadata.title}`
                          : track.fileName}
                      </p>
                      <p className="mt-0.5 truncate text-[10.5px] text-muted">
                        {statusInfo.label} · .{track.extension}
                      </p>
                    </div>
                  </button>
                </li>
              );
            })
          )}
        </ul>
      </aside>

      {/* Right Column: Interactive 3-level resolution workspace */}
      <section
        ref={rightPaneRef}
        className="content-surface custom-scrollbar flex min-h-0 min-w-0 flex-1 flex-col gap-4 overflow-y-auto rounded-[24px] p-5"
      >
        {/* Header + Local Audio Player */}
        <div className="flex flex-col gap-3 rounded-[18px] border border-[var(--content-border)] bg-[var(--content-card-bg)] p-4">
          <div className="flex flex-wrap items-start justify-between gap-3">
            <div className="min-w-0 flex-1">
              <div className="flex flex-wrap items-center gap-2">
                <h3
                  className="truncate text-[15px] font-semibold text-primary"
                  title={activeTrack.sourcePath}
                >
                  {activeTrack.fileName}
                </h3>
                <span className="rounded-md border border-[var(--content-border)] bg-[var(--content-card-bg)] px-2 py-0.5 text-[10px] font-semibold tracking-wider text-secondary">
                  .{activeTrack.extension}
                </span>
                <span
                  className={`rounded-full border px-2 py-0.5 text-[10px] font-semibold ${activeStatus.badgeClass}`}
                >
                  {activeStatus.label}
                </span>
              </div>
              <p className="mt-1 truncate text-[11.5px] text-muted">
                {t("review.folderMeta", {
                  folder: activeTrack.parentFolder,
                  size: formatFileSize(activeTrack.sizeBytes, language),
                })}
              </p>
              {humanNotice && (
                <p
                  className={`mt-1.5 text-[12px] font-medium ${
                    activeTrack.status === "failed"
                      ? "text-semantic-danger"
                      : "text-semantic-warning"
                  }`}
                >
                  {humanNotice}
                </p>
              )}
              {activeTrack.status === "failed" && activeTrack.reviewReason && (
                <p className="text-semantic-danger mt-1 rounded-[10px] border border-rose-500/25 bg-rose-500/8 px-2.5 py-1 text-[11.5px]">
                  {localizeBackendMessage(activeTrack.reviewReason, language)}
                </p>
              )}
            </div>

            {canKeepLocalTags && (
              <button
                type="button"
                onClick={handleKeepLocalTags}
                disabled={exportingKey !== null}
                title={t("review.keepLocalTagsTitle")}
                className="btn-semantic-success flex shrink-0 cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3.5 py-1.5 text-[12px] font-semibold disabled:cursor-not-allowed disabled:opacity-50"
              >
                <CheckCircle2 className="h-3.5 w-3.5 shrink-0" strokeWidth={2} />
                <span>{t("review.keepLocalTags")}</span>
              </button>
            )}
          </div>

          <LocalAudioPlayer
            sourcePath={activeTrack.sourcePath}
            fileName={activeTrack.fileName}
            fallbackDurationSecs={activeTrack.durationSecs}
          />
        </div>

        {actionError && (
          <div className="rounded-[14px] border badge-danger px-4 py-2.5 text-[12px]">
            {actionError}
          </div>
        )}

        {/* Mécanisme 2 : Barre de recherche rapide à la volée */}
        <div className="rounded-[18px] border border-[var(--content-border)] bg-[var(--content-card-bg)] p-4">
          <div className="mb-2.5 flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-[13px] font-semibold text-primary">
              <Search className="h-4 w-4 text-sky-400" />
              <h4>{t("review.quickSearchTitle")}</h4>
              <span className="badge-info rounded-full border px-2 py-0.5 text-[10px] font-semibold">
                {t("review.quickSearchBadgeApi")}
              </span>
            </div>

            {/* Unified 7-source custom Liquid Glass popover */}
            <div ref={sourceMenuRef} className="relative flex items-center gap-2">
              <span className="text-[11px] font-medium text-muted">
                {t("review.sourceLabel")}
              </span>
              <button
                type="button"
                disabled={isSearching}
                onClick={() => setSourceMenuOpen((prev) => !prev)}
                aria-haspopup="listbox"
                aria-expanded={sourceMenuOpen}
                aria-label={t("review.sourceAria")}
                className="liquid-glass-pill flex cursor-pointer items-center gap-1.5 rounded-full px-3.5 py-1.5 text-[11.5px] font-semibold text-primary disabled:cursor-not-allowed disabled:opacity-50"
              >
                <span>
                  {QUICK_SEARCH_SOURCES.find((s) => s.id === searchSource)
                    ?.label ?? "Auto"}
                </span>
                <ChevronDown
                  className={`h-3.5 w-3.5 text-secondary transition-transform duration-150 ${
                    sourceMenuOpen ? "rotate-180" : ""
                  }`}
                />
              </button>

              {sourceMenuOpen && (
                <div
                  role="listbox"
                  aria-label={t("review.sourceListAria")}
                  className="modal-surface absolute right-0 top-full z-40 mt-1.5 w-52 rounded-[16px] p-1.5"
                >
                  {QUICK_SEARCH_SOURCES.map((opt) => {
                    const isSelected = searchSource === opt.id;
                    const needsToken = opt.id === "discogs" && !hasDiscogsToken;
                    return (
                      <button
                        key={opt.id}
                        type="button"
                        role="option"
                        aria-selected={isSelected}
                        onClick={() => {
                          setSearchSource(opt.id);
                          setSourceMenuOpen(false);
                        }}
                        className={`flex w-full cursor-pointer items-center justify-between gap-2 rounded-[10px] px-3 py-1.5 text-left text-[12px] font-medium transition-colors ${
                          isSelected
                            ? "bg-sky-500/15 text-primary"
                            : "text-secondary hover:bg-[var(--content-card-hover)] hover:text-primary"
                        }`}
                      >
                        <span className="flex min-w-0 items-center gap-1.5 truncate">
                          <span>{opt.label}</span>
                          {needsToken && (
                            <span className="text-[10px] font-normal text-muted">
                              {t("review.tokenRequired")}
                            </span>
                          )}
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
          </div>

          <form
            onSubmit={(e) => void handleQuickSearch(e)}
            className="flex gap-2"
          >
            <input
              type="text"
              value={quickQuery}
              onChange={(e) => {
                quickQueryDirtyRef.current = true;
                setQuickQuery(e.target.value);
              }}
              placeholder={
                searchSource === "youtube" || searchSource === "soundcloud"
                  ? t("review.quickSearchPlaceholderYtdlp")
                  : t("review.quickSearchPlaceholderDefault")
              }
              className="min-w-0 flex-1 rounded-full border border-[var(--content-border)] bg-[var(--content-bg)] px-4 py-2 text-[12.5px] text-primary placeholder:text-muted focus:border-sky-400/60 focus:outline-none"
            />
            <button
              type="submit"
              disabled={isSearching || !quickQuery.trim()}
              className="liquid-glass-pill flex shrink-0 cursor-pointer items-center gap-2 rounded-full px-4 py-2 text-[12.5px] font-medium text-primary disabled:cursor-not-allowed disabled:opacity-50"
            >
              {isSearching ? (
                <>
                  <Loader2 className="h-3.5 w-3.5 animate-spin text-sky-400" />
                  <span>{t("common.searching")}</span>
                </>
              ) : (
                <>
                  <Search className="h-3.5 w-3.5 text-sky-400" />
                  <span>{t("common.search")}</span>
                </>
              )}
            </button>
          </form>
        </div>

        {/* Mécanisme 1 : Suggestions probables (Top 3 à 5, mise en page sans troncature) */}
        <div className="rounded-[18px] border border-[var(--content-border)] bg-[var(--content-card-bg)] p-4">
          <div className="mb-3 flex items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-[13px] font-semibold text-primary">
              <Sparkles className="h-4 w-4 text-sky-400" />
              <h4>{t("review.suggestionsTitle", { count: suggestions.length })}</h4>
            </div>
            <span className="text-[11px] text-muted">
              {t("review.suggestionsHint")}
            </span>
          </div>

          {suggestions.length === 0 ? (
            <p className="rounded-[12px] border border-dashed border-[var(--content-border)] px-4 py-4 text-center text-[12px] text-muted">
              {t("review.noSuggestions")}
            </p>
          ) : (
            <ul className="flex flex-col gap-3.5">
              {suggestions.map((cand, idx) => {
                const key = `candidate-${idx}`;
                const isBusy = exportingKey === key;
                const isPendingThisCard =
                  pendingDivergence !== null &&
                  pendingDivergence.trackId === activeTrack.id &&
                  pendingDivergence.idx === idx;
                const platformLabel =
                  cand.platform ??
                  (cand.source === "deezer"
                    ? "Deezer"
                    : cand.source === "music_brainz"
                      ? "MusicBrainz"
                      : cand.source === "discogs"
                        ? "Discogs"
                        : cand.source === "yt_dlp"
                          ? cand.storefront
                          : "Apple Music");
                const sourceBadgeClass =
                  platformLabel === "YouTube"
                    ? "badge-youtube"
                    : platformLabel === "SoundCloud"
                      ? "badge-soundcloud"
                      : platformLabel === "Deezer"
                        ? "badge-deezer"
                        : platformLabel === "MusicBrainz"
                          ? "badge-musicbrainz"
                          : platformLabel === "Discogs"
                            ? "badge-discogs"
                            : "badge-info";
                const showViewAlbum = canViewCandidateAlbum(cand);

                return (
                  <li
                    key={`${activeTrack.id}-${platformLabel}-${cand.artist}-${cand.title}-${cand.album}-${idx}`}
                    className={`rounded-[16px] border p-4 shadow-[0_2px_10px_rgba(0,0,0,0.08)] transition-colors ${
                      isPendingThisCard
                        ? "border-amber-400/65 bg-[var(--content-bg)] ring-1 ring-amber-400/35"
                        : "border-[var(--content-border)] bg-[var(--content-bg)] hover:border-sky-400/45"
                    }`}
                  >
                    <div className="flex items-start gap-3">
                      {cand.artworkUrl ? (
                        <img
                          src={cand.artworkUrl}
                          alt={cand.album}
                          className="h-12 w-12 shrink-0 rounded-[10px] border border-[var(--content-border)] object-cover"
                        />
                      ) : (
                        <div className="flex h-12 w-12 shrink-0 items-center justify-center rounded-[10px] border border-[var(--content-border)] bg-[var(--content-card-bg)] text-sky-400">
                          <Music className="h-4 w-4" />
                        </div>
                      )}

                      <div className="min-w-0 flex-1">
                        <div className="flex items-start justify-between gap-2">
                          <p className="text-[13.5px] font-semibold leading-snug text-primary">
                            {cand.artist} — {cand.title}
                          </p>
                          <div className="flex shrink-0 items-center gap-1.5">
                            {(() => {
                              const releaseBadge = getReleaseTypeBadge(cand, t);
                              return releaseBadge ? (
                                <span
                                  className={`shrink-0 whitespace-nowrap rounded-full border px-2 py-0.5 text-[10px] font-semibold ${releaseBadge.className}`}
                                >
                                  {releaseBadge.label}
                                </span>
                              ) : null;
                            })()}
                            <span
                              className={`shrink-0 whitespace-nowrap rounded-full border px-2 py-0.5 text-[10px] font-semibold ${sourceBadgeClass}`}
                            >
                              {platformLabel}
                            </span>
                          </div>
                        </div>
                        <p className="mt-1 text-[11.5px] text-secondary">
                          {cand.album}
                          {cand.year ? ` (${cand.year})` : ""}
                          {cand.genre ? ` · ${cand.genre}` : ""}
                          {cand.trackNumber
                            ? ` · #${cand.trackNumber}${cand.trackTotal ? `/${cand.trackTotal}` : ""}`
                            : ""}
                          {cand.durationSecs
                            ? ` · ${formatDuration(cand.durationSecs)}`
                            : ""}
                        </p>
                      </div>
                    </div>

                    {isPendingThisCard && pendingDivergence && (
                      <div className="mt-3 rounded-[12px] border border-amber-400/45 bg-amber-500/10 p-3">
                        <div className="text-semantic-warning flex items-center gap-2 text-[12px] font-semibold">
                          <AlertTriangle className="h-4 w-4 shrink-0" />
                          <span>{t("review.divergenceTitle")}</span>
                        </div>
                        <ul className="mt-1.5 flex flex-col gap-0.5 text-[11.5px] text-secondary">
                          {pendingDivergence.divergence.titleMismatch && (
                            <li>
                              {t("review.divergenceTitleMismatch", {
                                source:
                                  pendingDivergence.divergence.titleMismatch
                                    .source,
                                candidate:
                                  pendingDivergence.divergence.titleMismatch
                                    .candidate,
                              })}
                            </li>
                          )}
                          {pendingDivergence.divergence.durationMismatch && (
                            <li>
                              {t("review.divergenceDurationMismatch", {
                                source: formatDuration(
                                  pendingDivergence.divergence.durationMismatch
                                    .sourceSecs,
                                ),
                                candidate: formatDuration(
                                  pendingDivergence.divergence.durationMismatch
                                    .candidateSecs,
                                ),
                                delta:
                                  pendingDivergence.divergence.durationMismatch
                                    .deltaSecs,
                              })}
                            </li>
                          )}
                        </ul>
                        <div className="mt-2.5 flex items-center justify-end gap-2">
                          <button
                            type="button"
                            onClick={() => setPendingDivergence(null)}
                            className="liquid-glass-pill cursor-pointer whitespace-nowrap rounded-full px-3 py-1 text-[11.5px] font-medium text-secondary hover:text-primary"
                          >
                            {t("common.cancel")}
                          </button>
                          <button
                            type="button"
                            onClick={() => {
                              if (pendingDivergence.mode === "validate") {
                                commitValidateCandidate(
                                  pendingDivergence.candidate,
                                  pendingDivergence.trackId,
                                );
                              } else {
                                void commitApplyCandidate(
                                  pendingDivergence.candidate,
                                  pendingDivergence.idx,
                                  pendingDivergence.trackId,
                                );
                              }
                            }}
                            className="btn-semantic-danger cursor-pointer whitespace-nowrap rounded-full px-3 py-1 text-[11.5px] font-semibold"
                          >
                            {t("review.divergenceApplyAnyway")}
                          </button>
                        </div>
                      </div>
                    )}

                    <div className="mt-3 flex flex-wrap items-center justify-between gap-2 border-t border-[var(--content-divider)] pt-2.5">
                      <div>
                        {showViewAlbum && (
                          <button
                            type="button"
                            onClick={() => void handleOpenAlbumModal(cand)}
                            disabled={exportingKey !== null}
                            title={t("review.viewAlbumTitle")}
                            className="liquid-glass-pill inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3 py-1 text-[11.5px] font-medium text-secondary hover:text-primary disabled:opacity-50"
                          >
                            <Disc3 className="h-3.5 w-3.5 text-sky-400" />
                            <span>{t("review.viewAlbum")}</span>
                          </button>
                        )}
                      </div>

                      <div className="flex flex-wrap items-center justify-end gap-2">
                        <button
                          type="button"
                          onClick={() => handlePrefillFromCandidate(cand)}
                          disabled={exportingKey !== null}
                          className="liquid-glass-pill cursor-pointer whitespace-nowrap rounded-full px-3 py-1 text-[11.5px] font-medium text-secondary hover:text-primary disabled:opacity-50"
                        >
                          {t("common.edit")}
                        </button>

                        <button
                          type="button"
                          onClick={() =>
                            handleValidateCandidate(cand, idx, activeTrack.id)
                          }
                          disabled={exportingKey !== null}
                          title={t("review.validateTitle")}
                          className="liquid-glass-pill flex cursor-pointer items-center gap-1 whitespace-nowrap rounded-full px-3 py-1 text-[11.5px] font-medium text-primary disabled:opacity-50"
                        >
                          <Check className="h-3.5 w-3.5 text-emerald-400" />
                          <span>{t("review.validate")}</span>
                        </button>

                        <button
                          type="button"
                          onClick={() =>
                            void handleApplyCandidate(cand, idx, activeTrack.id)
                          }
                          disabled={exportingKey !== null}
                          className="liquid-glass-primary flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3.5 py-1 text-[11.5px] font-semibold disabled:cursor-not-allowed disabled:opacity-55"
                        >
                          {isBusy ? (
                            <Loader2 className="h-3.5 w-3.5 animate-spin" />
                          ) : (
                            <Upload className="h-3.5 w-3.5" />
                          )}
                          <span>{t("review.export")}</span>
                        </button>
                      </div>
                    </div>
                  </li>
                );
              })}
            </ul>
          )}
        </div>

        {/* Mécanisme 3 : Formulaire 100 % manuel + import pochette locale */}
        <form
          ref={manualFormRef}
          onSubmit={(e) => void handleManualExport(e)}
          className={`rounded-[18px] border bg-[var(--content-card-bg)] p-4 transition-all duration-300 ${
            isFormHighlighted
              ? "border-sky-400/75 ring-2 ring-sky-400/30 shadow-[0_0_28px_var(--accent-glow)]"
              : "border-[var(--content-border)]"
          }`}
        >
          <div className="mb-3 flex items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-[13px] font-semibold text-primary">
              <Wand2 className="h-4 w-4 text-sky-400" />
              <h4>{t("review.manualFormTitle")}</h4>
            </div>
            <span className="text-[11px] text-muted">
              {t("review.manualFormSubtitle", {
                mode:
                  exportMode === "dynamic"
                    ? t("common.exportDynamic")
                    : t("common.exportFlat"),
              })}
            </span>
          </div>

          <div className="flex flex-col gap-4 lg:flex-row">
            {/* Artwork picker column */}
            <div className="flex w-full shrink-0 flex-col items-center gap-2.5 lg:w-[156px]">
              <div className="flex h-36 w-36 items-center justify-center overflow-hidden rounded-[16px] border border-[var(--content-border)] bg-[var(--content-bg)]">
                {previewArtworkSrc && !previewLoadError ? (
                  <img
                    src={previewArtworkSrc}
                    alt={t("review.artworkPreviewAlt")}
                    onError={() => setPreviewLoadError(true)}
                    className="h-full w-full object-cover"
                  />
                ) : (
                  <div className="flex flex-col items-center gap-1 text-center text-muted">
                    <Music className="h-6 w-6" />
                    <span className="text-[10.5px]">
                      {t("review.noArtwork")}
                    </span>
                  </div>
                )}
              </div>

              <div className="flex w-full flex-col gap-1.5">
                <button
                  type="button"
                  onClick={() => void handlePickLocalArtwork()}
                  disabled={exportingKey !== null}
                  className="liquid-glass-pill flex w-full cursor-pointer items-center justify-center gap-1.5 rounded-full px-3 py-1.5 text-[11.5px] font-medium text-primary"
                >
                  <ImagePlus className="h-3.5 w-3.5 text-sky-400" />
                  <span>{t("review.pickImage")}</span>
                </button>

                <button
                  type="button"
                  onClick={handleToggleArtworkPicker}
                  disabled={exportingKey !== null}
                  className={`flex w-full cursor-pointer items-center justify-center gap-1.5 rounded-full px-3 py-1.5 text-[11.5px] font-medium transition-all ${
                    showArtworkPicker
                      ? "liquid-glass-active text-primary"
                      : "liquid-glass-pill text-secondary hover:text-primary"
                  }`}
                >
                  <Sparkles className="h-3.5 w-3.5 text-sky-400" />
                  <span>{t("review.onlineArtwork")}</span>
                </button>

                {(form.localArtworkPath || form.artworkUrl) && (
                  <button
                    type="button"
                    onClick={() =>
                      setForm((prev) => ({
                        ...prev,
                        localArtworkPath: "",
                        artworkUrl: "",
                      }))
                    }
                    className="flex w-full cursor-pointer items-center justify-center gap-1 rounded-full py-1 text-[11px] text-muted hover:text-rose-400"
                  >
                    <Trash2 className="h-3 w-3" />
                    <span>{t("review.removeArtwork")}</span>
                  </button>
                )}
              </div>
            </div>

            {/* Metadata inputs grid */}
            <div className="grid min-w-0 flex-1 gap-3 sm:grid-cols-2">
              <label className="flex flex-col gap-1">
                <span className="text-[11px] font-medium text-secondary">
                  {t("review.field.title")}
                </span>
                <input
                  ref={titleInputRef}
                  type="text"
                  required
                  value={form.title}
                  onChange={(e) =>
                    setForm((prev) => ({ ...prev, title: e.target.value }))
                  }
                  className="rounded-[12px] border border-[var(--content-border)] bg-[var(--content-bg)] px-3 py-2 text-[12.5px] text-primary focus:border-sky-400/60 focus:outline-none"
                />
              </label>

              <label className="flex flex-col gap-1">
                <span className="text-[11px] font-medium text-secondary">
                  {t("review.field.artist")}
                </span>
                <input
                  type="text"
                  required
                  value={form.artist}
                  onChange={(e) =>
                    setForm((prev) => ({ ...prev, artist: e.target.value }))
                  }
                  className="rounded-[12px] border border-[var(--content-border)] bg-[var(--content-bg)] px-3 py-2 text-[12.5px] text-primary focus:border-sky-400/60 focus:outline-none"
                />
              </label>

              <label className="flex flex-col gap-1">
                <span className="text-[11px] font-medium text-secondary">
                  {t("review.field.albumArtist")}
                </span>
                <input
                  type="text"
                  value={form.albumArtist}
                  onChange={(e) =>
                    setForm((prev) => ({
                      ...prev,
                      albumArtist: e.target.value,
                    }))
                  }
                  placeholder={t("review.field.albumArtistPlaceholder")}
                  className="rounded-[12px] border border-[var(--content-border)] bg-[var(--content-bg)] px-3 py-2 text-[12.5px] text-primary placeholder:text-muted focus:border-sky-400/60 focus:outline-none"
                />
              </label>

              <label className="flex flex-col gap-1">
                <span className="text-[11px] font-medium text-secondary">
                  {t("review.field.album")}
                </span>
                <input
                  type="text"
                  value={form.album}
                  onChange={(e) =>
                    setForm((prev) => ({ ...prev, album: e.target.value }))
                  }
                  placeholder={t("review.field.albumPlaceholder")}
                  className="rounded-[12px] border border-[var(--content-border)] bg-[var(--content-bg)] px-3 py-2 text-[12.5px] text-primary placeholder:text-muted focus:border-sky-400/60 focus:outline-none"
                />
              </label>

              <div className="grid grid-cols-2 gap-2">
                <label className="flex flex-col gap-1">
                  <span className="text-[11px] font-medium text-secondary">
                    {t("review.field.year")}
                  </span>
                  <input
                    type="number"
                    min={1900}
                    max={2100}
                    value={form.year}
                    onChange={(e) =>
                      setForm((prev) => ({ ...prev, year: e.target.value }))
                    }
                    className="rounded-[12px] border border-[var(--content-border)] bg-[var(--content-bg)] px-3 py-2 text-[12.5px] text-primary focus:border-sky-400/60 focus:outline-none"
                  />
                </label>

                <label className="flex flex-col gap-1">
                  <span className="text-[11px] font-medium text-secondary">
                    {t("review.field.genre")}
                  </span>
                  <input
                    type="text"
                    value={form.genre}
                    onChange={(e) =>
                      setForm((prev) => ({ ...prev, genre: e.target.value }))
                    }
                    placeholder={t("review.field.genrePlaceholder")}
                    className="rounded-[12px] border border-[var(--content-border)] bg-[var(--content-bg)] px-3 py-2 text-[12.5px] text-primary placeholder:text-muted focus:border-sky-400/60 focus:outline-none"
                  />
                </label>
              </div>

              <div className={`grid gap-2 ${proDjMode ? "grid-cols-2 sm:grid-cols-4" : "grid-cols-2"}`}>
                <label className="flex flex-col gap-1">
                  <span className="text-[11px] font-medium text-secondary">
                    {t("review.field.trackNumber")}
                  </span>
                  <input
                    type="number"
                    min={1}
                    value={form.trackNumber}
                    onChange={(e) =>
                      setForm((prev) => ({
                        ...prev,
                        trackNumber: e.target.value,
                      }))
                    }
                    className="rounded-[12px] border border-[var(--content-border)] bg-[var(--content-bg)] px-3 py-2 text-[12.5px] text-primary focus:border-sky-400/60 focus:outline-none"
                  />
                </label>

                <label className="flex flex-col gap-1">
                  <span className="text-[11px] font-medium text-secondary">
                    {t("review.field.discNumber")}
                  </span>
                  <input
                    type="number"
                    min={1}
                    value={form.discNumber}
                    onChange={(e) =>
                      setForm((prev) => ({
                        ...prev,
                        discNumber: e.target.value,
                      }))
                    }
                    className="rounded-[12px] border border-[var(--content-border)] bg-[var(--content-bg)] px-3 py-2 text-[12.5px] text-primary focus:border-sky-400/60 focus:outline-none"
                  />
                </label>

                {proDjMode && (
                  <>
                    <label className="flex flex-col gap-1">
                      <span className="text-[11px] font-medium text-secondary">
                        {t("review.field.bpm")}
                      </span>
                      <input
                        type="number"
                        min={20}
                        max={300}
                        value={form.bpm}
                        onChange={(e) =>
                          setForm((prev) => ({
                            ...prev,
                            bpm: e.target.value,
                          }))
                        }
                        placeholder="120"
                        className="rounded-[12px] border border-[var(--content-border)] bg-[var(--content-bg)] px-3 py-2 text-[12.5px] text-primary placeholder:text-muted focus:border-sky-400/60 focus:outline-none"
                      />
                    </label>

                    <label className="flex flex-col gap-1">
                      <div className="flex items-center justify-between gap-1.5">
                        <span className="text-[11px] font-medium text-secondary">
                          {t("review.field.key")}
                        </span>
                        {formatKeyBadge(form.initialKey, keyFormat) && (
                          <span className="badge-info rounded-full border px-1.5 py-0.5 text-[10px] font-semibold tabular-nums">
                            {formatKeyBadge(form.initialKey, keyFormat)}
                          </span>
                        )}
                      </div>
                      <div className="flex items-center gap-1.5">
                        <input
                          type="text"
                          value={form.initialKey}
                          onChange={(e) =>
                            setForm((prev) => ({
                              ...prev,
                              initialKey: e.target.value,
                            }))
                          }
                          placeholder={keyFormat === "camelot" ? "8A" : "Am"}
                          className="min-w-0 flex-1 rounded-[12px] border border-[var(--content-border)] bg-[var(--content-bg)] px-3 py-2 text-[12.5px] text-primary placeholder:text-muted focus:border-sky-400/60 focus:outline-none"
                        />
                        <button
                          type="button"
                          onClick={() => void handleDetectKey()}
                          disabled={isDetectingKey || !isTauriEnvironment()}
                          title={t("review.detectKeyTitle")}
                          aria-label={t("review.detectKeyAria")}
                          className="liquid-glass-pill flex h-[36px] w-[36px] shrink-0 cursor-pointer items-center justify-center rounded-[12px] text-sky-400 transition-colors hover:border-sky-400/50 disabled:cursor-not-allowed disabled:opacity-45"
                        >
                          {isDetectingKey ? (
                            <Loader2 className="h-3.5 w-3.5 animate-spin" />
                          ) : (
                            <Wand2 className="h-3.5 w-3.5" />
                          )}
                        </button>
                      </div>
                    </label>
                  </>
                )}
              </div>
            </div>
          </div>

          {showArtworkPicker && (
            <div className="mt-4 rounded-[14px] border border-[var(--content-border)] bg-[var(--content-bg)] p-3.5">
              <div className="mb-3 flex items-center justify-between gap-2">
                <div className="flex items-center gap-2 text-[12px] font-semibold text-primary">
                  <Sparkles className="h-3.5 w-3.5 text-sky-400" />
                  <span>{t("review.artworkPickerTitle")}</span>
                </div>
                <button
                  type="button"
                  onClick={() => setShowArtworkPicker(false)}
                  aria-label={t("review.closeArtworkPickerAria")}
                  className="flex h-6 w-6 cursor-pointer items-center justify-center rounded-full text-muted hover:bg-white/10 hover:text-primary"
                >
                  <X className="h-3.5 w-3.5" />
                </button>
              </div>

              {/* Direct web image URL input */}
              <div className="mb-2.5 flex flex-col gap-1.5">
                <div className="flex gap-2">
                  <div className="relative flex min-w-0 flex-1 items-center">
                    <Link2 className="pointer-events-none absolute left-3 h-3.5 w-3.5 text-muted" />
                    <input
                      type="url"
                      value={directArtworkUrl}
                      onFocus={(e) => e.currentTarget.select()}
                      onChange={(e) => {
                        setDirectUrlError(null);
                        setDirectArtworkUrl(e.target.value);
                      }}
                      onKeyDown={(e) => {
                        if (e.key === "Enter") {
                          e.preventDefault();
                          void handleApplyDirectArtworkUrl();
                        }
                      }}
                      placeholder={t("review.directUrlPlaceholder")}
                      className={`min-w-0 w-full rounded-full border border-[var(--content-border)] bg-[var(--content-card-bg)] py-1.5 pl-8 text-[12px] text-primary placeholder:text-muted focus:border-sky-400/60 focus:outline-none ${
                        directArtworkUrl ? "pr-8" : "pr-3.5"
                      }`}
                    />
                    {directArtworkUrl && (
                      <button
                        type="button"
                        onClick={() => {
                          setDirectArtworkUrl("");
                          setDirectUrlError(null);
                        }}
                        aria-label={t("review.clearUrlAria")}
                        title={t("review.clearUrlTitle")}
                        className="absolute right-2 flex h-5 w-5 cursor-pointer items-center justify-center rounded-full text-muted transition-colors hover:bg-white/10 hover:text-primary"
                      >
                        <X className="h-3 w-3" />
                      </button>
                    )}
                  </div>
                  <button
                    type="button"
                    onClick={() => void handleApplyDirectArtworkUrl()}
                    disabled={isApplyingArtworkUrl || !directArtworkUrl.trim()}
                    className="liquid-glass-pill flex shrink-0 cursor-pointer items-center gap-1.5 rounded-full px-3.5 py-1.5 text-[11.5px] font-medium text-primary disabled:cursor-not-allowed disabled:opacity-50"
                  >
                    {isApplyingArtworkUrl ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin text-sky-400" />
                    ) : (
                      <Check className="h-3.5 w-3.5 text-emerald-400" />
                    )}
                    <span>{t("common.apply")}</span>
                  </button>
                </div>
                {directUrlError && (
                  <p className="text-semantic-warning text-[11.5px] font-medium">
                    {directUrlError}
                  </p>
                )}
              </div>

              {/* Apple Music 16-cover search */}
              <div className="flex gap-2">
                <input
                  type="text"
                  value={artworkQuery}
                  onChange={(e) => setArtworkQuery(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") {
                      e.preventDefault();
                      void handleSearchArtworks();
                    }
                  }}
                  placeholder={t("review.searchAppleMusicPlaceholder")}
                  className="min-w-0 flex-1 rounded-full border border-[var(--content-border)] bg-[var(--content-card-bg)] px-3.5 py-1.5 text-[12px] text-primary placeholder:text-muted focus:border-sky-400/60 focus:outline-none"
                />
                <button
                  type="button"
                  onClick={() => void handleSearchArtworks()}
                  disabled={isSearchingArtwork || !artworkQuery.trim()}
                  className="liquid-glass-pill flex shrink-0 cursor-pointer items-center gap-1.5 rounded-full px-3.5 py-1.5 text-[11.5px] font-medium text-primary disabled:cursor-not-allowed disabled:opacity-50"
                >
                  {isSearchingArtwork ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin text-sky-400" />
                  ) : (
                    <Search className="h-3.5 w-3.5 text-sky-400" />
                  )}
                  <span>{t("review.searchShort")}</span>
                </button>
              </div>

              {artworkPickerError && (
                <p className="text-semantic-warning mt-2 text-[11.5px] font-medium">
                  {artworkPickerError}
                </p>
              )}

              {artworkResults.length > 0 && (
                <div className="custom-scrollbar mt-3 grid max-h-72 grid-cols-2 gap-2.5 overflow-y-auto pr-1 sm:grid-cols-4">
                  {artworkResults.map((cover, idx) => {
                    const isPicked =
                      !form.localArtworkPath &&
                      form.artworkUrl === cover.artworkUrl;
                    return (
                      <button
                        key={`${cover.artworkUrl}-${idx}`}
                        type="button"
                        onClick={() => {
                          setPreviewLoadError(false);
                          setForm((prev) => ({
                            ...prev,
                            artworkUrl: cover.artworkUrl,
                            localArtworkPath: "",
                          }));
                          setShowArtworkPicker(false);
                        }}
                        title={`${cover.artist} — ${cover.album || cover.title}${cover.year ? ` (${cover.year})` : ""}`}
                        className={`group flex cursor-pointer flex-col gap-1.5 rounded-[12px] border p-2 text-left transition-all ${
                          isPicked
                            ? "border-sky-400 bg-sky-500/10"
                            : "border-[var(--content-border)] bg-[var(--content-card-bg)] hover:border-sky-400/60 hover:bg-[var(--content-card-hover)]"
                        }`}
                      >
                        <div className="aspect-square w-full overflow-hidden rounded-[8px] border border-[var(--content-border)]">
                          <img
                            src={cover.previewUrl}
                            alt={cover.album || cover.title}
                            className="h-full w-full object-cover transition-transform duration-200 group-hover:scale-105"
                          />
                        </div>
                        <div className="min-w-0">
                          <p className="truncate text-[11px] font-semibold text-primary">
                            {cover.album || cover.title}
                          </p>
                          <p className="truncate text-[10px] text-muted">
                            {cover.artist}
                            {cover.year ? ` · ${cover.year}` : ""}
                          </p>
                        </div>
                      </button>
                    );
                  })}
                </div>
              )}
            </div>
          )}

          <div className="mt-4 flex flex-wrap items-center justify-end gap-2.5">
            <button
              type="button"
              onClick={handleManualValidate}
              disabled={
                exportingKey !== null ||
                !form.title.trim() ||
                !form.artist.trim()
              }
              title={t("review.validateTagsTitle")}
              className="liquid-glass-pill flex cursor-pointer items-center gap-1.5 rounded-full px-4 py-2 text-[12.5px] font-medium text-primary disabled:cursor-not-allowed disabled:opacity-50"
            >
              <Check className="h-4 w-4 text-emerald-400" />
              <span>{t("review.validateTags")}</span>
            </button>

            <button
              type="submit"
              disabled={
                exportingKey !== null ||
                !form.title.trim() ||
                !form.artist.trim()
              }
              className="liquid-glass-primary flex cursor-pointer items-center gap-2 rounded-full px-5 py-2 text-[12.5px] font-semibold disabled:cursor-not-allowed disabled:opacity-55"
            >
              {exportingKey === "manual" ? (
                <>
                  <Loader2 className="h-4 w-4 animate-spin" />
                  <span>{t("review.exporting")}</span>
                </>
              ) : (
                <>
                  <Upload className="h-4 w-4" />
                  <span>{t("review.saveAndExport")}</span>
                </>
              )}
            </button>
          </div>
        </form>
      </section>

      {/* Modale « Voir l'album » (#90) */}
      {albumModal.open && (
        <div
          role="dialog"
          aria-modal="true"
          aria-label={t("review.albumModalTitle")}
          onClick={() => setAlbumModal((prev) => ({ ...prev, open: false }))}
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/55 p-4 backdrop-blur-sm"
        >
          <div
            onClick={(e) => e.stopPropagation()}
            className="modal-surface animate-hig-popover flex max-h-[82dvh] w-full max-w-2xl flex-col overflow-hidden rounded-[24px]"
          >
            <div className="flex items-start justify-between gap-3 border-b border-[var(--content-divider)] px-5 py-4">
              <div className="flex min-w-0 items-center gap-3.5">
                {albumModal.data?.artworkUrl ? (
                  <img
                    src={albumModal.data.artworkUrl}
                    alt={albumModal.data.album}
                    className="h-14 w-14 shrink-0 rounded-[12px] border border-[var(--content-border)] object-cover shadow-sm"
                  />
                ) : (
                  <div className="flex h-14 w-14 shrink-0 items-center justify-center rounded-[12px] border border-[var(--content-border)] bg-[var(--content-card-bg)] text-sky-400">
                    <Disc3 className="h-6 w-6" />
                  </div>
                )}
                <div className="min-w-0">
                  <p className="text-[10.5px] font-semibold uppercase tracking-wider text-muted">
                    {t("review.albumModalTitle")}
                  </p>
                  <h4 className="truncate text-[16px] font-semibold text-primary">
                    {albumModal.data?.album || albumModal.requestAlbum}
                  </h4>
                  <p className="truncate text-[12px] text-secondary">
                    {albumModal.data?.albumArtist || albumModal.requestArtist}
                    {albumModal.data?.year ? ` · ${albumModal.data.year}` : ""}
                    {albumModal.data?.genre ? ` · ${albumModal.data.genre}` : ""}
                    {albumModal.data
                      ? ` · ${tp("common.trackCount.one", "common.trackCount.other", albumModal.data.tracks.length)}`
                      : ""}
                  </p>
                </div>
              </div>

              <button
                type="button"
                onClick={() =>
                  setAlbumModal((prev) => ({ ...prev, open: false }))
                }
                aria-label={t("review.albumModalCloseAria")}
                className="flex h-8 w-8 shrink-0 cursor-pointer items-center justify-center rounded-full text-muted transition-colors hover:bg-white/10 hover:text-primary"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            {albumModal.data && albumModal.data.tracks.length > 6 && (
              <div className="border-b border-[var(--content-divider)] px-5 py-2.5">
                <div className="flex items-center gap-2 rounded-full border border-[var(--content-border)] bg-[var(--content-bg)] px-3 py-1.5">
                  <Search className="h-3.5 w-3.5 shrink-0 text-muted" />
                  <input
                    type="text"
                    value={albumModal.filter}
                    onChange={(e) =>
                      setAlbumModal((prev) => ({
                        ...prev,
                        filter: e.target.value,
                      }))
                    }
                    placeholder={t("review.albumModalFilterPlaceholder")}
                    className="min-w-0 flex-1 bg-transparent text-[12px] text-primary placeholder:text-muted focus:outline-none"
                  />
                  {albumModal.filter && (
                    <button
                      type="button"
                      onClick={() =>
                        setAlbumModal((prev) => ({ ...prev, filter: "" }))
                      }
                      className="cursor-pointer text-muted hover:text-primary"
                    >
                      <X className="h-3.5 w-3.5" />
                    </button>
                  )}
                </div>
              </div>
            )}

            <div className="custom-scrollbar min-h-0 flex-1 overflow-y-auto px-4 py-3">
              {albumModal.loading ? (
                <div className="flex items-center justify-center gap-2.5 py-12 text-[13px] text-secondary">
                  <Loader2 className="h-4 w-4 animate-spin text-sky-400" />
                  <span>{t("review.albumModalLoading")}</span>
                </div>
              ) : albumModal.error ? (
                <div className="rounded-[14px] border badge-danger px-4 py-3 text-[12.5px]">
                  {albumModal.error}
                </div>
              ) : !albumModal.data || albumModal.data.tracks.length === 0 ? (
                <p className="py-10 text-center text-[12.5px] text-muted">
                  {t("review.albumModalEmpty")}
                </p>
              ) : (
                (() => {
                  const q = normalizeSearchFold(albumModal.filter);
                  const visibleTracks = q
                    ? albumModal.data.tracks.filter(
                        (tr) =>
                          normalizeSearchFold(tr.title).includes(q) ||
                          normalizeSearchFold(tr.artist).includes(q) ||
                          String(tr.trackNumber ?? "").includes(q),
                      )
                    : albumModal.data.tracks;

                  const discNumbers = new Set(
                    visibleTracks.map((tr) => tr.discNumber ?? 1),
                  );
                  const showDiscHeaders = discNumbers.size > 1;
                  let lastDisc = -1;

                  if (visibleTracks.length === 0) {
                    return (
                      <p className="py-10 text-center text-[12.5px] text-muted">
                        {t("review.albumModalEmpty")}
                      </p>
                    );
                  }

                  return (
                    <ul className="flex flex-col gap-1">
                      {visibleTracks.map((tr, trIdx) => {
                        const disc = tr.discNumber ?? 1;
                        const renderDiscHeader =
                          showDiscHeaders && disc !== lastDisc;
                        lastDisc = disc;

                        return (
                          <li
                            key={`${disc}-${tr.trackNumber ?? trIdx}-${tr.title}`}
                            className="flex flex-col"
                          >
                            {renderDiscHeader && (
                              <div className="mb-1 mt-2 px-2 text-[10.5px] font-semibold uppercase tracking-wider text-muted">
                                {t("review.albumModalDisc", { disc })}
                              </div>
                            )}
                            <div className="flex items-center justify-between gap-3 rounded-[12px] border border-transparent px-2.5 py-2 transition-colors hover:border-[var(--content-border)] hover:bg-[var(--content-card-hover)]">
                              <div className="flex min-w-0 flex-1 items-center gap-3">
                                <span className="numeric-tabular w-6 shrink-0 text-right text-[11.5px] font-semibold text-muted">
                                  {tr.trackNumber ?? trIdx + 1}
                                </span>
                                <div className="min-w-0 flex-1">
                                  <p className="truncate text-[13px] font-medium text-primary">
                                    {tr.title}
                                  </p>
                                  {tr.artist &&
                                    tr.artist !==
                                      albumModal.data?.albumArtist && (
                                      <p className="truncate text-[11px] text-secondary">
                                        {tr.artist}
                                      </p>
                                    )}
                                </div>
                              </div>

                              <div className="flex shrink-0 items-center gap-2">
                                {tr.durationSecs && (
                                  <span className="numeric-tabular text-[11.5px] text-muted">
                                    {formatDuration(tr.durationSecs)}
                                  </span>
                                )}
                                <button
                                  type="button"
                                  onClick={() => {
                                    handlePrefillFromCandidate(tr);
                                    setAlbumModal((prev) => ({
                                      ...prev,
                                      open: false,
                                    }));
                                  }}
                                  className="liquid-glass-pill cursor-pointer whitespace-nowrap rounded-full px-2.5 py-1 text-[11px] font-medium text-secondary hover:text-primary"
                                >
                                  {t("review.albumModalPrefill")}
                                </button>
                                <button
                                  type="button"
                                  onClick={() => {
                                    setAlbumModal((prev) => ({
                                      ...prev,
                                      open: false,
                                    }));
                                    commitValidateCandidate(tr, activeTrack.id);
                                  }}
                                  className="liquid-glass-primary flex cursor-pointer items-center gap-1 whitespace-nowrap rounded-full px-3 py-1 text-[11px] font-semibold"
                                >
                                  <Check className="h-3 w-3" />
                                  <span>{t("review.validate")}</span>
                                </button>
                              </div>
                            </div>
                          </li>
                        );
                      })}
                    </ul>
                  );
                })()
              )}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
