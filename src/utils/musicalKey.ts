import type { KeyFormat } from "../types/track";

export interface MusicalKeyPair {
  standard: string;
  camelot: string;
}

const CAMELOT_TABLE: ReadonlyArray<MusicalKeyPair> = [
  // Majeures (B)
  { standard: "B", camelot: "1B" },
  { standard: "F#", camelot: "2B" },
  { standard: "Db", camelot: "3B" },
  { standard: "Ab", camelot: "4B" },
  { standard: "Eb", camelot: "5B" },
  { standard: "Bb", camelot: "6B" },
  { standard: "F", camelot: "7B" },
  { standard: "C", camelot: "8B" },
  { standard: "G", camelot: "9B" },
  { standard: "D", camelot: "10B" },
  { standard: "A", camelot: "11B" },
  { standard: "E", camelot: "12B" },
  // Mineures (A)
  { standard: "Abm", camelot: "1A" },
  { standard: "Ebm", camelot: "2A" },
  { standard: "Bbm", camelot: "3A" },
  { standard: "Fm", camelot: "4A" },
  { standard: "Cm", camelot: "5A" },
  { standard: "Gm", camelot: "6A" },
  { standard: "Dm", camelot: "7A" },
  { standard: "Am", camelot: "8A" },
  { standard: "Em", camelot: "9A" },
  { standard: "Bm", camelot: "10A" },
  { standard: "F#m", camelot: "11A" },
  { standard: "C#m", camelot: "12A" },
];

const PC_TO_MAJOR: ReadonlyArray<MusicalKeyPair> = [
  { standard: "C", camelot: "8B" },
  { standard: "Db", camelot: "3B" },
  { standard: "D", camelot: "10B" },
  { standard: "Eb", camelot: "5B" },
  { standard: "E", camelot: "12B" },
  { standard: "F", camelot: "7B" },
  { standard: "F#", camelot: "2B" },
  { standard: "G", camelot: "9B" },
  { standard: "Ab", camelot: "4B" },
  { standard: "A", camelot: "11B" },
  { standard: "Bb", camelot: "6B" },
  { standard: "B", camelot: "1B" },
];

const PC_TO_MINOR: ReadonlyArray<MusicalKeyPair> = [
  { standard: "Cm", camelot: "5A" },
  { standard: "C#m", camelot: "12A" },
  { standard: "Dm", camelot: "7A" },
  { standard: "Ebm", camelot: "2A" },
  { standard: "Em", camelot: "9A" },
  { standard: "Fm", camelot: "4A" },
  { standard: "F#m", camelot: "11A" },
  { standard: "Gm", camelot: "6A" },
  { standard: "Abm", camelot: "1A" },
  { standard: "Am", camelot: "8A" },
  { standard: "Bbm", camelot: "3A" },
  { standard: "Bm", camelot: "10A" },
];

const NOTE_BASE_PC: Record<string, number> = {
  C: 0,
  D: 2,
  E: 4,
  F: 5,
  G: 7,
  A: 9,
  B: 11,
};

export function parseMusicalKey(raw?: string | null): MusicalKeyPair | null {
  const trimmed = raw?.trim();
  if (!trimmed) return null;

  const upper = trimmed.toUpperCase().replace(/^0(?=\d[AB]$)/, "");
  const camelotMatch = CAMELOT_TABLE.find((entry) => entry.camelot === upper);
  if (camelotMatch) return camelotMatch;

  const normalized = trimmed
    .replace(/♯/g, "#")
    .replace(/♭/g, "b")
    .replace(/[\s\-_]/g, "");
  if (!normalized) return null;

  const basePc = NOTE_BASE_PC[normalized[0].toUpperCase()];
  if (basePc === undefined) return null;

  let rest = normalized.slice(1);
  let accidental = 0;
  if (rest.startsWith("#")) {
    accidental = 1;
    rest = rest.slice(1);
  } else if (rest.startsWith("b") || rest.startsWith("B")) {
    accidental = -1;
    rest = rest.slice(1);
  }

  const suffix = rest.toLowerCase();
  let isMinor = false;
  if (suffix === "m" || suffix === "min" || suffix === "minor" || suffix === "moll") {
    isMinor = true;
  } else if (suffix !== "" && suffix !== "maj" && suffix !== "major" && suffix !== "dur") {
    return null;
  }

  const pc = ((basePc + accidental) % 12 + 12) % 12;
  return isMinor ? PC_TO_MINOR[pc] : PC_TO_MAJOR[pc];
}

export function formatKeyBadge(
  raw: string | undefined,
  format: KeyFormat = "camelot",
): string | null {
  const trimmed = raw?.trim();
  if (!trimmed) return null;
  const pair = parseMusicalKey(trimmed);
  if (!pair) return trimmed;
  return format === "camelot"
    ? `${pair.camelot} · ${pair.standard}`
    : `${pair.standard} · ${pair.camelot}`;
}

export function formatKeyPrimary(
  raw: string | undefined,
  format: KeyFormat = "camelot",
): string | null {
  const trimmed = raw?.trim();
  if (!trimmed) return null;
  const pair = parseMusicalKey(trimmed);
  if (!pair) return trimmed;
  return format === "camelot" ? pair.camelot : pair.standard;
}
