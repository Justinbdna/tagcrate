import { getLanguage, getLocale, translate, type Language } from "../i18n";

export function formatFileSize(
  bytes: number,
  language: Language = getLanguage(),
): string {
  const units =
    language === "en" ? ["B", "KB", "MB", "GB"] : ["o", "Ko", "Mo", "Go"];
  if (bytes <= 0) return `0 ${units[0]}`;
  const exponent = Math.min(
    Math.floor(Math.log(bytes) / Math.log(1024)),
    units.length - 1,
  );
  const value = bytes / 1024 ** exponent;
  const formatted =
    exponent === 0
      ? Math.round(value).toString()
      : value.toLocaleString(getLocale(language), {
          minimumFractionDigits: value < 10 ? 1 : 0,
          maximumFractionDigits: 1,
        });
  return `${formatted} ${units[exponent]}`;
}

export function formatDuration(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds <= 0) return "";
  const total = Math.round(seconds);
  const hrs = Math.floor(total / 3600);
  const mins = Math.floor((total % 3600) / 60);
  const secs = total % 60;
  if (hrs > 0) {
    return `${hrs}:${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`;
  }
  return `${mins}:${String(secs).padStart(2, "0")}`;
}

export function formatDuplicateBadgeLabel(
  count: number,
  language: Language = getLanguage(),
): string {
  if (count <= 2) return translate(language, "tracks.duplicateBadge.pair");
  if (count === 3) return translate(language, "tracks.duplicateBadge.triple");
  if (count === 4) return translate(language, "tracks.duplicateBadge.quadruple");
  return translate(language, "tracks.duplicateBadge.many", { count });
}
