import { useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  AlertCircle,
  AlertTriangle,
  ArrowLeft,
  Check,
  ChevronDown,
  Loader2,
  Music,
  Settings,
  Sparkles,
  Tag,
  Wand2,
  X,
} from "lucide-react";
import {
  aiGeneratePlaylistProposal,
  isTauriEnvironment,
  syncMcpLibrarySnapshot,
  toLocalAssetUrl,
} from "../../services/tauriBridge";
import type {
  AiPlaylistProposal,
  AiProposedTrack,
  AudioTrackItem,
  KeyFormat,
  PlaylistTrackInput,
} from "../../types/track";
import { formatDuration } from "../../utils/format";
import { formatKeyBadge } from "../../utils/musicalKey";

interface AiPlaylistGeneratorModalProps {
  open: boolean;
  onClose: () => void;
  libraryTracks: AudioTrackItem[];
  proDjMode: boolean;
  keyFormat: KeyFormat;
  onCreateFromProposal: (
    name: string,
    description: string | undefined,
    tracks: PlaylistTrackInput[],
  ) => Promise<boolean>;
  onOpenSettings: () => void;
  onGoToLibrary: () => void;
}

const PROMPT_EXAMPLES: ReadonlyArray<{ label: string; prompt: string }> = [
  {
    label: "Soirée énergie",
    prompt:
      "Playlist dynamique pour une soirée énergique, progression fluide et morceaux entraînants.",
  },
  {
    label: "Chill fin de nuit",
    prompt:
      "Ambiance chill et planante pour une fin de nuit calme, tempos posés et sonorités douces.",
  },
  {
    label: "Focus sans paroles",
    prompt:
      "Sélection idéale pour travailler et rester concentré, de préférence instrumentale ou minimaliste.",
  },
];

const PROMPT_GENRES: ReadonlyArray<string> = [
  "Pop",
  "Hip-Hop / Rap",
  "R&B / Soul",
  "Électro / House",
  "Rock",
  "Jazz",
  "Classique / Bandes originales",
  "Reggaeton / Latino",
  "Afrobeats / Dancehall",
  "Chill / Lo-Fi",
];

const frenchPlural = new Intl.PluralRules("fr-FR");

function formatTrackCount(count: number): string {
  return `${count} ${frenchPlural.select(count) === "one" ? "piste" : "pistes"}`;
}

function formatSelectedTrackSummary(selected: number, total: number): string {
  const isOne = frenchPlural.select(selected) === "one";
  return `${selected} ${isOne ? "piste sélectionnée" : "pistes sélectionnées"} sur ${total}`;
}

function resolveProposedArtwork(
  track: AiProposedTrack,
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

function toPlaylistInput(track: AiProposedTrack): PlaylistTrackInput {
  return {
    filePath: track.filePath,
    title: track.title,
    artist: track.artist,
    album: track.album,
    durationSecs: track.durationSecs,
    format: track.format,
    bpm: track.bpm,
    initialKey: track.initialKey,
    artworkUrl: track.artworkUrl,
    localArtworkPath: track.localArtworkPath,
    embeddedArtworkPath: track.embeddedArtworkPath,
  };
}

export function AiPlaylistGeneratorModal({
  open,
  onClose,
  libraryTracks,
  proDjMode,
  keyFormat,
  onCreateFromProposal,
  onOpenSettings,
  onGoToLibrary,
}: AiPlaylistGeneratorModalProps) {
  const [prompt, setPrompt] = useState("");
  const [isGenerating, setIsGenerating] = useState(false);
  const [isCreating, setIsCreating] = useState(false);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);
  const [proposal, setProposal] = useState<AiPlaylistProposal | null>(null);
  const [editedName, setEditedName] = useState("");
  const [editedDescription, setEditedDescription] = useState("");
  const [selectedIndexIds, setSelectedIndexIds] = useState<Set<number>>(
    () => new Set(),
  );
  const [brokenArtworkUrls, setBrokenArtworkUrls] = useState<Set<string>>(
    () => new Set(),
  );
  const [genreMenuOpen, setGenreMenuOpen] = useState(false);

  const promptInputRef = useRef<HTMLTextAreaElement | null>(null);
  const genreButtonRef = useRef<HTMLButtonElement | null>(null);
  const genreListRef = useRef<HTMLDivElement | null>(null);

  const libraryByPath = useMemo(() => {
    const map = new Map<string, AudioTrackItem>();
    for (const t of libraryTracks) {
      map.set(t.sourcePath, t);
      if (t.exportedPath) map.set(t.exportedPath, t);
    }
    return map;
  }, [libraryTracks]);

  useEffect(() => {
    if (!open) return;
    if (!proposal) {
      window.setTimeout(() => promptInputRef.current?.focus(), 40);
    }
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !isGenerating && !isCreating) {
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [open, proposal, isGenerating, isCreating, onClose]);

  useEffect(() => {
    if (!open) {
      setErrorMessage(null);
      setGenreMenuOpen(false);
    }
  }, [open]);

  useEffect(() => {
    if (!genreMenuOpen) return;
    const handlePointerDown = (event: MouseEvent) => {
      const target = event.target as Node;
      if (
        genreButtonRef.current &&
        !genreButtonRef.current.contains(target) &&
        genreListRef.current &&
        !genreListRef.current.contains(target)
      ) {
        setGenreMenuOpen(false);
      }
    };
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.stopPropagation();
        setGenreMenuOpen(false);
      }
    };
    const handleResize = () => setGenreMenuOpen(false);
    window.addEventListener("mousedown", handlePointerDown);
    window.addEventListener("keydown", handleKeyDown, true);
    window.addEventListener("resize", handleResize);
    return () => {
      window.removeEventListener("mousedown", handlePointerDown);
      window.removeEventListener("keydown", handleKeyDown, true);
      window.removeEventListener("resize", handleResize);
    };
  }, [genreMenuOpen]);

  const handleSelectGenre = (genre: string) => {
    setPrompt((prev) => {
      const trimmed = prev.trim();
      if (!trimmed) {
        return `Playlist ${genre} cohérente et sélectionnée uniquement parmi les titres correspondants.`;
      }
      if (trimmed.toLowerCase().includes(genre.toLowerCase())) {
        return trimmed;
      }
      const sep = /[.!?]$/.test(trimmed) ? " " : " — ";
      return `${trimmed}${sep}style ${genre}`;
    });
    setErrorMessage(null);
    setGenreMenuOpen(false);
    promptInputRef.current?.focus();
  };

  if (!open) return null;

  const hasLibrary = libraryTracks.length > 0;
  const isDesktop = isTauriEnvironment();

  const selectedTracks = proposal
    ? proposal.tracks.filter((t) => selectedIndexIds.has(t.indexId))
    : [];

  const selectedDurationSecs = selectedTracks.reduce(
    (acc, t) => acc + (t.durationSecs ?? 0),
    0,
  );

  const handleGenerate = async () => {
    const cleaned = prompt.trim();
    if (!cleaned || !hasLibrary || isGenerating) return;
    if (!isDesktop) {
      setErrorMessage(
        "La génération de playlists IA nécessite l'application desktop TagCrate (Tauri).",
      );
      return;
    }

    setErrorMessage(null);
    setIsGenerating(true);
    try {
      await syncMcpLibrarySnapshot(libraryTracks);
      const nextProposal = await aiGeneratePlaylistProposal(cleaned);
      setProposal(nextProposal);
      setEditedName(nextProposal.name);
      setEditedDescription(nextProposal.description);
      setSelectedIndexIds(new Set(nextProposal.tracks.map((t) => t.indexId)));
    } catch (err) {
      const msg =
        err instanceof Error
          ? err.message
          : typeof err === "string"
            ? err
            : "Impossible de générer une proposition de playlist.";
      setErrorMessage(msg);
    } finally {
      setIsGenerating(false);
    }
  };

  const toggleTrackSelection = (indexId: number) => {
    setSelectedIndexIds((prev) => {
      const next = new Set(prev);
      if (next.has(indexId)) {
        next.delete(indexId);
      } else {
        next.add(indexId);
      }
      return next;
    });
  };

  const handleCreatePlaylist = async () => {
    if (!proposal || isCreating) return;
    const cleanName = editedName.trim();
    if (!cleanName || selectedTracks.length === 0) return;

    setIsCreating(true);
    setErrorMessage(null);
    try {
      const created = await onCreateFromProposal(
        cleanName,
        editedDescription.trim() || undefined,
        selectedTracks.map(toPlaylistInput),
      );
      if (created) {
        setProposal(null);
        setPrompt("");
        setEditedName("");
        setEditedDescription("");
        setSelectedIndexIds(new Set());
        onClose();
      } else {
        setErrorMessage("Impossible d'enregistrer la nouvelle playlist.");
      }
    } finally {
      setIsCreating(false);
    }
  };

  const handleBackToPrompt = () => {
    setProposal(null);
    setErrorMessage(null);
  };

  const handleOpenSettingsFromModal = () => {
    onClose();
    onOpenSettings();
  };

  const handleGoToLibraryFromModal = () => {
    onClose();
    onGoToLibrary();
  };

  const showSettingsShortcut =
    Boolean(errorMessage) &&
    (errorMessage!.toLowerCase().includes("lm studio") ||
      errorMessage!.toLowerCase().includes("clé api") ||
      errorMessage!.toLowerCase().includes("paramètres") ||
      errorMessage!.toLowerCase().includes("401") ||
      errorMessage!.toLowerCase().includes("modèle") ||
      errorMessage!.toLowerCase().includes("joignable") ||
      errorMessage!.toLowerCase().includes("joindre"));

  return createPortal(
    <div
      role="dialog"
      aria-modal="true"
      aria-labelledby="ai-playlist-generator-title"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget && !isGenerating && !isCreating) {
          onClose();
        }
      }}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/55 p-4 backdrop-blur-md"
    >
      <div className="modal-surface-solid relative flex max-h-[86vh] w-full max-w-2xl flex-col overflow-hidden rounded-[24px] p-5 sm:p-6">
        {/* Modal Header */}
        <div className="flex items-start justify-between gap-3">
          <div className="flex min-w-0 items-center gap-3">
            <div className="liquid-glass-primary flex h-10 w-10 shrink-0 items-center justify-center rounded-[12px]">
              <Sparkles className="h-5 w-5 text-white" strokeWidth={2} />
            </div>
            <div className="min-w-0">
              <h2
                id="ai-playlist-generator-title"
                className="truncate text-[17px] font-semibold tracking-[-0.02em] text-primary"
              >
                {proposal
                  ? "Prévisualisation de la playlist IA"
                  : "Générer une playlist avec l'IA"}
              </h2>
              <p className="numeric-tabular mt-0.5 text-[12px] text-secondary">
                {proposal
                  ? `${formatTrackCount(proposal.analyzedTrackCount)} analysées sur ${proposal.totalLibraryCount} · ${proposal.modelUsed}`
                  : hasLibrary
                    ? `${formatTrackCount(libraryTracks.length)} disponibles dans l'index local`
                    : "Aucune piste indexée pour le moment"}
              </p>
            </div>
          </div>

          <button
            type="button"
            disabled={isGenerating || isCreating}
            onClick={onClose}
            aria-label="Fermer"
            className="flex h-8 w-8 shrink-0 cursor-pointer items-center justify-center rounded-full text-secondary transition-colors hover:bg-[var(--content-card-hover)] hover:text-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50 disabled:cursor-not-allowed disabled:opacity-40"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* Body */}
        {!hasLibrary ? (
          <div className="modal-subcard-solid mt-5 flex flex-col items-center justify-center rounded-[16px] px-6 py-8 text-center">
            <div className="modal-field-solid mb-3 flex h-12 w-12 items-center justify-center rounded-[14px]">
              <Music className="h-5 w-5 text-sky-400" strokeWidth={1.85} />
            </div>
            <p className="text-[14px] font-semibold text-primary">
              Votre bibliothèque audio est vide
            </p>
            <p className="mt-1 max-w-[44ch] text-[12.5px] leading-relaxed text-secondary">
              Importez d&apos;abord vos morceaux dans la Bibliothèque pour que
              l&apos;Assistant IA puisse composer une playlist uniquement à
              partir de vos fichiers réels.
            </p>
            <div className="mt-5 flex flex-wrap items-center justify-center gap-2">
              <button
                type="button"
                onClick={handleGoToLibraryFromModal}
                className="liquid-glass-primary inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-4 py-2 text-[12.5px] font-semibold transition-transform active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50"
              >
                <ArrowLeft className="h-3.5 w-3.5" />
                <span>Aller à la bibliothèque</span>
              </button>
              <button
                type="button"
                onClick={onClose}
                className="liquid-glass-pill cursor-pointer whitespace-nowrap rounded-full px-4 py-2 text-[12.5px] font-medium text-secondary hover:text-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50"
              >
                Fermer
              </button>
            </div>
          </div>
        ) : !proposal ? (
          /* Step 1: Natural-language prompt input */
          <div className="mt-4 flex flex-col gap-4">
            <div className="flex flex-col gap-2">
              <label
                htmlFor="ai-prompt-textarea"
                className="text-[12px] font-semibold text-primary"
              >
                Décrivez l&apos;ambiance, le genre ou l&apos;occasion
              </label>
              <textarea
                ref={promptInputRef}
                id="ai-prompt-textarea"
                rows={3}
                value={prompt}
                disabled={isGenerating}
                onChange={(e) => setPrompt(e.target.value)}
                onKeyDown={(e) => {
                  if ((e.metaKey || e.ctrlKey) && e.key === "Enter") {
                    e.preventDefault();
                    void handleGenerate();
                  }
                }}
                placeholder="Ex. Un set House et French Touch progressif autour de 122 BPM pour bien démarrer la soirée…"
                className="modal-field-solid w-full resize-none rounded-[14px] px-3.5 py-2.5 text-[13px] leading-relaxed text-primary placeholder:text-muted focus:border-sky-400/60 focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/40 disabled:opacity-60"
              />

              {/* 3 Quick Example Chips + Scrollable 10-Genre Picker */}
              <div className="flex flex-wrap items-center gap-1.5 pt-0.5">
                <span className="mr-1 text-[11px] font-medium text-muted">
                  Exemples :
                </span>
                {PROMPT_EXAMPLES.map((example) => (
                  <button
                    key={example.label}
                    type="button"
                    disabled={isGenerating}
                    onClick={() => {
                      setPrompt(example.prompt);
                      setErrorMessage(null);
                      promptInputRef.current?.focus();
                    }}
                    className="modal-subcard-solid inline-flex cursor-pointer items-center gap-1 whitespace-nowrap rounded-full px-3 py-1 text-[11.5px] font-medium text-primary transition-all hover:border-sky-400/50 active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50 disabled:cursor-not-allowed disabled:opacity-50"
                  >
                    <Wand2 className="h-3 w-3 text-sky-400" />
                    <span>{example.label}</span>
                  </button>
                ))}

                <div className="relative">
                  <button
                    ref={genreButtonRef}
                    type="button"
                    disabled={isGenerating}
                    aria-haspopup="listbox"
                    aria-expanded={genreMenuOpen}
                    onClick={() => setGenreMenuOpen((prev) => !prev)}
                    className="modal-subcard-solid inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3 py-1 text-[11.5px] font-medium text-primary transition-all hover:border-sky-400/50 active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50 disabled:cursor-not-allowed disabled:opacity-50"
                  >
                    <Tag className="h-3 w-3 text-sky-400" />
                    <span>Genre…</span>
                    <ChevronDown
                      className={`h-3 w-3 text-secondary transition-transform duration-150 ${
                        genreMenuOpen ? "rotate-180" : ""
                      }`}
                    />
                  </button>

                  {genreMenuOpen &&
                    typeof document !== "undefined" &&
                    (() => {
                      const rect =
                        genreButtonRef.current?.getBoundingClientRect();
                      const menuWidth = 232;
                      const menuMaxHeight = 224;
                      const openUp = rect
                        ? window.innerHeight - rect.bottom <
                            menuMaxHeight + 12 && rect.top > menuMaxHeight + 12
                        : false;
                      const top = rect
                        ? openUp
                          ? Math.max(8, rect.top - menuMaxHeight - 6)
                          : Math.min(
                              window.innerHeight - menuMaxHeight - 8,
                              rect.bottom + 6,
                            )
                        : 0;
                      const left = rect
                        ? Math.max(
                            8,
                            Math.min(window.innerWidth - menuWidth - 8, rect.left),
                          )
                        : 0;

                      return createPortal(
                        <div
                          ref={genreListRef}
                          role="listbox"
                          aria-label="Choisir un genre musical"
                          style={{ top, left, width: menuWidth }}
                          className={`modal-surface-solid custom-scrollbar fixed z-[60] max-h-56 overflow-y-auto rounded-[14px] p-1.5 ${
                            openUp ? "origin-bottom-left" : "origin-top-left"
                          }`}
                        >
                          {PROMPT_GENRES.map((genre) => (
                            <button
                              key={genre}
                              type="button"
                              role="option"
                              aria-selected={prompt
                                .toLowerCase()
                                .includes(genre.toLowerCase())}
                              onClick={() => handleSelectGenre(genre)}
                              className="flex w-full cursor-pointer items-center justify-between gap-2 whitespace-nowrap rounded-[9px] px-2.5 py-1.5 text-left text-[12px] font-medium text-primary transition-colors hover:bg-sky-500/15 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50"
                            >
                              <span className="truncate">{genre}</span>
                              {prompt
                                .toLowerCase()
                                .includes(genre.toLowerCase()) && (
                                <Check className="text-semantic-info h-3.5 w-3.5 shrink-0" />
                              )}
                            </button>
                          ))}
                        </div>,
                        document.body,
                      );
                    })()}
                </div>
              </div>
            </div>

            {isGenerating && (
              <div className="modal-subcard-solid flex items-center gap-3 rounded-[14px] px-4 py-3">
                <Loader2 className="h-4 w-4 shrink-0 animate-spin text-sky-400" />
                <div className="min-w-0">
                  <p className="text-[12.5px] font-medium text-primary">
                    Composition de la sélection en cours…
                  </p>
                  <p className="text-[11.5px] text-secondary">
                    L&apos;IA choisit parmi vos pistes vérifiées. Rien ne sera
                    créé avant votre validation.
                  </p>
                </div>
              </div>
            )}

            {errorMessage && (
              <div className="badge-danger flex flex-col gap-2.5 rounded-[14px] border px-3.5 py-3 text-[12px] leading-relaxed">
                <div className="flex items-start gap-2">
                  <AlertCircle className="mt-0.5 h-4 w-4 shrink-0" />
                  <span>{errorMessage}</span>
                </div>
                {showSettingsShortcut && (
                  <div className="pl-6">
                    <button
                      type="button"
                      onClick={handleOpenSettingsFromModal}
                      className="liquid-glass-pill inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3 py-1 text-[11.5px] font-semibold text-primary transition-transform active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50"
                    >
                      <Settings className="h-3.5 w-3.5 text-sky-400" />
                      <span>Ouvrir Paramètres → Assistant IA</span>
                    </button>
                  </div>
                )}
              </div>
            )}

            <div className="flex flex-wrap items-center justify-between gap-2 border-t border-[var(--content-divider)] pt-4">
              <button
                type="button"
                disabled={isGenerating}
                onClick={handleOpenSettingsFromModal}
                className="text-semantic-info inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap text-[11.5px] font-medium hover:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50 disabled:opacity-50"
              >
                <Settings className="h-3.5 w-3.5" />
                <span>Configurer LM Studio / BYOK</span>
              </button>

              <div className="flex items-center gap-2">
                <button
                  type="button"
                  disabled={isGenerating}
                  onClick={onClose}
                  className="liquid-glass-pill cursor-pointer whitespace-nowrap rounded-full px-4 py-2 text-[12.5px] font-medium text-secondary hover:text-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50 disabled:opacity-50"
                >
                  Annuler
                </button>
                <button
                  type="button"
                  disabled={isGenerating || !prompt.trim()}
                  onClick={() => void handleGenerate()}
                  className="liquid-glass-primary inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-4 py-2 text-[12.5px] font-semibold transition-transform active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50 disabled:cursor-not-allowed disabled:opacity-45"
                >
                  {isGenerating ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  ) : (
                    <Sparkles className="h-3.5 w-3.5" strokeWidth={2} />
                  )}
                  <span>
                    {isGenerating ? "Génération…" : "Proposer une playlist"}
                  </span>
                </button>
              </div>
            </div>
          </div>
        ) : (
          /* Step 2: Mandatory Human Preview before creation (handles 0, 1 or N tracks cleanly) */
          <div className="mt-4 flex min-h-0 flex-1 flex-col gap-3.5">
            {proposal.tracks.length > 0 && (
              /* Editable Name & Description */
              <div className="grid gap-2.5 sm:grid-cols-2">
                <div className="flex flex-col gap-1">
                  <label
                    htmlFor="ai-proposal-name"
                    className="text-[11px] font-semibold uppercase tracking-wider text-muted"
                  >
                    Nom de la playlist
                  </label>
                  <input
                    id="ai-proposal-name"
                    type="text"
                    value={editedName}
                    onChange={(e) => setEditedName(e.target.value)}
                    placeholder="Nom de la playlist…"
                    className="modal-field-solid w-full rounded-[12px] px-3 py-2 text-[13px] font-medium text-primary placeholder:text-muted focus:border-sky-400/60 focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/40"
                  />
                </div>

                <div className="flex flex-col gap-1">
                  <label
                    htmlFor="ai-proposal-description"
                    className="text-[11px] font-semibold uppercase tracking-wider text-muted"
                  >
                    Description
                  </label>
                  <input
                    id="ai-proposal-description"
                    type="text"
                    value={editedDescription}
                    onChange={(e) => setEditedDescription(e.target.value)}
                    placeholder="Description optionnelle…"
                    className="modal-field-solid w-full rounded-[12px] px-3 py-2 text-[12.5px] text-primary placeholder:text-muted focus:border-sky-400/60 focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/40"
                  />
                </div>
              </div>
            )}

            {/* Reasoning & Anti-Hallucination Guard Notice */}
            {(proposal.reasoning || proposal.rejectedIds.length > 0) && (
              <div className="modal-subcard-solid space-y-2 rounded-[14px] px-3.5 py-2.5">
                {proposal.reasoning && (
                  <p className="text-[12px] leading-relaxed text-secondary">
                    <span className="font-semibold text-primary">
                      Note IA :{" "}
                    </span>
                    {proposal.reasoning}
                  </p>
                )}
                {proposal.rejectedIds.length > 0 && (
                  <p className="numeric-tabular text-semantic-warning flex items-center gap-1.5 text-[11.5px] font-medium">
                    <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
                    <span>
                      {proposal.rejectedIds.length}{" "}
                      {frenchPlural.select(proposal.rejectedIds.length) ===
                      "one"
                        ? "identifiant inexistant proposé par le modèle a été écarté"
                        : "identifiants inexistants proposés par le modèle ont été écartés"}{" "}
                      par la vérification Rust.
                    </span>
                  </p>
                )}
              </div>
            )}

            {proposal.tracks.length === 0 ? (
              /* Clean 0-track state: honest explanation, zero crash */
              <div className="modal-field-solid flex flex-col items-center justify-center rounded-[14px] px-6 py-8 text-center">
                <div className="modal-subcard-solid mb-3 flex h-11 w-11 items-center justify-center rounded-[12px]">
                  <Music className="h-5 w-5 text-sky-400" strokeWidth={1.85} />
                </div>
                <p className="text-[14px] font-semibold text-primary">
                  Aucune piste ne correspond strictement à cette demande
                </p>
                <p className="mt-1 max-w-[46ch] text-[12px] leading-relaxed text-secondary">
                  L&apos;Assistant IA a volontairement évité d&apos;ajouter des
                  titres hors sujet. Essayez d&apos;élargir votre consigne ou
                  d&apos;importer d&apos;autres morceaux.
                </p>
              </div>
            ) : (
              <>
                {/* Selection Summary Bar */}
                <div className="flex flex-wrap items-center justify-between gap-2 px-0.5 text-[12px]">
                  <span className="numeric-tabular font-medium text-primary">
                    {formatSelectedTrackSummary(
                      selectedTracks.length,
                      proposal.tracks.length,
                    )}
                    {selectedDurationSecs > 0
                      ? ` · ${formatDuration(selectedDurationSecs)}`
                      : ""}
                  </span>
                  {proposal.tracks.length > 1 && (
                    <div className="flex items-center gap-2">
                      <button
                        type="button"
                        onClick={() =>
                          setSelectedIndexIds(
                            new Set(proposal.tracks.map((t) => t.indexId)),
                          )
                        }
                        className="text-semantic-info cursor-pointer whitespace-nowrap text-[11.5px] font-medium hover:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50"
                      >
                        Tout cocher
                      </button>
                      <span className="text-muted">·</span>
                      <button
                        type="button"
                        onClick={() => setSelectedIndexIds(new Set())}
                        className="cursor-pointer whitespace-nowrap text-[11.5px] font-medium text-secondary hover:text-primary hover:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50"
                      >
                        Tout décocher
                      </button>
                    </div>
                  )}
                </div>

                {/* Proposed Tracks Checklist */}
                <div className="modal-field-solid custom-scrollbar min-h-0 flex-1 overflow-y-auto rounded-[14px] p-1.5">
                  <ul className="space-y-1">
                    {proposal.tracks.map((track, idx) => {
                      const checked = selectedIndexIds.has(track.indexId);
                      const artSrc = resolveProposedArtwork(track, libraryByPath);
                      const showArt = Boolean(
                        artSrc && !brokenArtworkUrls.has(artSrc),
                      );
                      const keyBadge = track.initialKey
                        ? formatKeyBadge(track.initialKey, keyFormat)
                        : null;

                      return (
                        <li key={track.indexId}>
                          <div
                            onClick={() => toggleTrackSelection(track.indexId)}
                            className={`flex cursor-pointer items-center gap-2.5 rounded-[10px] px-2.5 py-2 transition-colors ${
                              checked
                                ? "modal-subcard-solid"
                                : "opacity-55 hover:bg-[var(--content-card-hover)] hover:opacity-80"
                            }`}
                          >
                            <button
                              type="button"
                              role="checkbox"
                              aria-checked={checked}
                              aria-label={`Sélectionner ${track.title}`}
                              onClick={(e) => {
                                e.stopPropagation();
                                toggleTrackSelection(track.indexId);
                              }}
                              className={`flex h-4 w-4 shrink-0 cursor-pointer items-center justify-center rounded-[6px] border transition-all duration-150 active:scale-[0.92] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/65 ${
                                checked
                                  ? "border-[var(--accent-primary)] bg-[var(--accent-primary)] text-white shadow-[0_1px_4px_var(--accent-glow)]"
                                  : "border-[var(--content-border)] bg-transparent text-transparent hover:border-[var(--accent-primary)]/60"
                              }`}
                            >
                              {checked && (
                                <svg
                                  viewBox="0 0 12 12"
                                  fill="none"
                                  aria-hidden="true"
                                  className="h-2.5 w-2.5"
                                >
                                  <path
                                    d="M2.25 6.25L4.75 8.75L9.75 3.5"
                                    stroke="currentColor"
                                    strokeWidth="2"
                                    strokeLinecap="round"
                                    strokeLinejoin="round"
                                  />
                                </svg>
                              )}
                            </button>

                            <span className="numeric-tabular w-5 shrink-0 text-center text-[11px] font-medium text-muted">
                              {idx + 1}
                            </span>

                            <div className="modal-field-solid flex h-9 w-9 shrink-0 items-center justify-center overflow-hidden rounded-[8px]">
                              {showArt && artSrc ? (
                                <img
                                  src={artSrc}
                                  alt=""
                                  onError={() =>
                                    setBrokenArtworkUrls((prev) => {
                                      const next = new Set(prev);
                                      next.add(artSrc);
                                      return next;
                                    })
                                  }
                                  className="h-full w-full object-cover"
                                />
                              ) : (
                                <Music className="h-4 w-4 text-muted" />
                              )}
                            </div>

                            <div className="min-w-0 flex-1">
                              <p className="truncate text-[12.5px] font-semibold text-primary">
                                {track.title}
                              </p>
                              <p className="truncate text-[11.5px] text-secondary">
                                {track.artist}
                                {track.album ? ` · ${track.album}` : ""}
                              </p>
                            </div>

                            <div className="numeric-tabular flex shrink-0 items-center gap-2 text-[11px] text-muted">
                              {proDjMode && track.bpm ? (
                                <span className="modal-field-solid rounded-full px-2 py-0.5 font-medium text-secondary">
                                  {track.bpm} BPM
                                </span>
                              ) : null}
                              {proDjMode && keyBadge ? (
                                <span className="modal-field-solid rounded-full px-2 py-0.5 font-medium text-sky-400">
                                  {keyBadge}
                                </span>
                              ) : null}
                              {track.durationSecs ? (
                                <span>{formatDuration(track.durationSecs)}</span>
                              ) : null}
                            </div>
                          </div>
                        </li>
                      );
                    })}
                  </ul>
                </div>
              </>
            )}

            {errorMessage && (
              <div className="badge-danger flex items-center gap-2 rounded-[12px] border px-3 py-2 text-[12px]">
                <AlertCircle className="h-3.5 w-3.5 shrink-0" />
                <span>{errorMessage}</span>
              </div>
            )}

            {/* Preview Footer Actions */}
            <div className="flex flex-wrap items-center justify-between gap-2 border-t border-[var(--content-divider)] pt-3.5">
              <button
                type="button"
                disabled={isCreating}
                onClick={handleBackToPrompt}
                className="liquid-glass-pill inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-3.5 py-2 text-[12px] font-medium text-primary transition-transform active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50 disabled:opacity-50"
              >
                <ArrowLeft className="h-3.5 w-3.5" />
                <span>Modifier la consigne</span>
              </button>

              <div className="flex items-center gap-2">
                <button
                  type="button"
                  disabled={isCreating}
                  onClick={onClose}
                  className="liquid-glass-pill cursor-pointer whitespace-nowrap rounded-full px-4 py-2 text-[12px] font-medium text-secondary hover:text-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50 disabled:opacity-50"
                >
                  Annuler
                </button>
                <button
                  type="button"
                  disabled={
                    isCreating ||
                    !editedName.trim() ||
                    selectedTracks.length === 0
                  }
                  onClick={() => void handleCreatePlaylist()}
                  className="liquid-glass-primary inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-4 py-2 text-[12.5px] font-semibold transition-transform active:scale-[0.97] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/50 disabled:cursor-not-allowed disabled:opacity-45"
                >
                  {isCreating ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  ) : (
                    <Check className="h-3.5 w-3.5" strokeWidth={2.2} />
                  )}
                  <span>
                    {isCreating ? "Création…" : "Créer la playlist"}
                  </span>
                </button>
              </div>
            </div>
          </div>
        )}
      </div>
    </div>,
    document.body,
  );
}
