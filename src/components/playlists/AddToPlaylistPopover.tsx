import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { ListMusic, Plus } from "lucide-react";
import { useI18n } from "../../hooks/useI18n";
import type { Playlist } from "../../types/track";

interface AddToPlaylistPopoverProps {
  anchorEl: HTMLElement | null;
  playlists: Playlist[];
  title?: string;
  onSelectPlaylist: (playlistId: string) => void;
  onCreateAndAdd: (name: string) => void;
  onClose: () => void;
}

const POPOVER_WIDTH = 264;
const POPOVER_MARGIN = 8;

export function AddToPlaylistPopover({
  anchorEl,
  playlists,
  title,
  onSelectPlaylist,
  onCreateAndAdd,
  onClose,
}: AddToPlaylistPopoverProps) {
  const { t, tp } = useI18n();
  const resolvedTitle = title ?? t("playlistPopover.defaultTitle");
  const popoverRef = useRef<HTMLDivElement | null>(null);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const [newName, setNewName] = useState("");
  const [position, setPosition] = useState<{
    top: number;
    left: number;
    originClass: string;
  } | null>(null);

  useLayoutEffect(() => {
    if (!anchorEl) return;
    const rect = anchorEl.getBoundingClientRect();
    const estimatedHeight = Math.min(340, 120 + playlists.length * 40);
    const spaceBelow = window.innerHeight - rect.bottom;
    const openUp = spaceBelow < estimatedHeight + POPOVER_MARGIN && rect.top > estimatedHeight;
    const top = openUp
      ? Math.max(POPOVER_MARGIN, rect.top - estimatedHeight - POPOVER_MARGIN)
      : Math.min(
          window.innerHeight - estimatedHeight - POPOVER_MARGIN,
          rect.bottom + POPOVER_MARGIN,
        );
    const idealLeft = rect.right - POPOVER_WIDTH;
    const left = Math.max(
      POPOVER_MARGIN,
      Math.min(window.innerWidth - POPOVER_WIDTH - POPOVER_MARGIN, idealLeft),
    );
    setPosition({
      top,
      left,
      originClass: openUp ? "origin-bottom-right" : "origin-top-right",
    });
  }, [anchorEl, playlists.length]);

  useEffect(() => {
    if (!anchorEl) return;
    const handlePointerDown = (event: PointerEvent) => {
      const target = event.target as Node;
      if (
        popoverRef.current &&
        !popoverRef.current.contains(target) &&
        !anchorEl.contains(target)
      ) {
        onClose();
      }
    };
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        onClose();
      }
    };
    const handleScroll = (event: Event) => {
      if (
        popoverRef.current &&
        popoverRef.current.contains(event.target as Node)
      ) {
        return;
      }
      onClose();
    };
    const handleResize = () => {
      onClose();
    };
    window.addEventListener("pointerdown", handlePointerDown);
    window.addEventListener("keydown", handleKeyDown);
    window.addEventListener("scroll", handleScroll, true);
    window.addEventListener("resize", handleResize);
    return () => {
      window.removeEventListener("pointerdown", handlePointerDown);
      window.removeEventListener("keydown", handleKeyDown);
      window.removeEventListener("scroll", handleScroll, true);
      window.removeEventListener("resize", handleResize);
    };
  }, [anchorEl, onClose]);

  if (!anchorEl || typeof document === "undefined") return null;

  const handleCreateSubmit = (event: React.FormEvent) => {
    event.preventDefault();
    const cleaned = newName.trim();
    if (!cleaned) {
      inputRef.current?.focus();
      return;
    }
    setNewName("");
    onCreateAndAdd(cleaned);
    onClose();
  };

  return createPortal(
    <div
      ref={popoverRef}
      role="dialog"
      aria-label={resolvedTitle}
      style={{
        width: `${POPOVER_WIDTH}px`,
        top: position?.top ?? -9999,
        left: position?.left ?? -9999,
      }}
      className={`modal-surface fixed z-[60] rounded-[16px] p-1.5 transition-opacity duration-150 ${
        position?.originClass ?? "origin-top-right"
      }`}
    >
      <div className="px-2.5 pb-1.5 pt-1 text-[11px] font-semibold uppercase tracking-[0.1em] text-muted">
        {resolvedTitle}
      </div>

      {playlists.length > 0 ? (
        <ul className="custom-scrollbar max-h-[188px] space-y-0.5 overflow-y-auto px-0.5">
          {playlists.map((playlist) => (
            <li key={playlist.id}>
              <button
                type="button"
                onClick={() => {
                  onSelectPlaylist(playlist.id);
                  onClose();
                }}
                className="flex w-full cursor-pointer items-center justify-between gap-2 rounded-[10px] px-2.5 py-2 text-left text-[12.5px] font-medium text-primary transition-colors hover:bg-[var(--content-card-hover)]"
              >
                <span className="flex min-w-0 items-center gap-2">
                  <ListMusic
                    className="h-3.5 w-3.5 shrink-0 text-sky-400"
                    strokeWidth={1.9}
                  />
                  <span className="truncate">{playlist.name}</span>
                </span>
                <span className="numeric-tabular shrink-0 whitespace-nowrap text-[11px] text-muted">
                  {tp(
                    "common.trackCount.one",
                    "common.trackCount.other",
                    playlist.tracks.length,
                  )}
                </span>
              </button>
            </li>
          ))}
        </ul>
      ) : (
        <p className="px-2.5 py-2 text-[12px] text-muted">
          {t("playlistPopover.empty")}
        </p>
      )}

      <form
        onSubmit={handleCreateSubmit}
        className="mt-1.5 flex items-center gap-1.5 border-t border-[var(--content-divider)] px-0.5 pt-1.5"
      >
        <input
          ref={inputRef}
          type="text"
          value={newName}
          onChange={(e) => setNewName(e.target.value)}
          placeholder={t("playlistPopover.newPlaceholder")}
          aria-label={t("playlistPopover.newAria")}
          className="min-w-0 flex-1 rounded-[10px] border border-[var(--content-border)] bg-[var(--content-card-bg)] px-2.5 py-1.5 text-[12px] text-primary placeholder:text-muted focus:border-sky-400/60 focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent-primary)]/40"
        />
        <button
          type="submit"
          disabled={newName.trim().length === 0}
          className="liquid-glass-primary inline-flex shrink-0 cursor-pointer items-center gap-1 whitespace-nowrap rounded-[10px] px-2.5 py-1.5 text-[11.5px] font-semibold disabled:cursor-not-allowed disabled:opacity-45"
        >
          <Plus className="h-3.5 w-3.5" strokeWidth={2.2} />
          <span>{t("common.create")}</span>
        </button>
      </form>
    </div>,
    document.body,
  );
}
