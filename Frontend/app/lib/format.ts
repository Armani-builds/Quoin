/** Locale-aware date formatting that tolerates missing or invalid values. */
function format(
  value: string | number | Date | null | undefined,
  options: Intl.DateTimeFormatOptions,
  fallback: string,
): string {
  if (value === null || value === undefined || value === "") return fallback;
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return fallback;
  return new Intl.DateTimeFormat(undefined, options).format(date);
}

export function formatDate(
  value: string | number | Date | null | undefined,
  fallback = "-",
): string {
  return format(value, { dateStyle: "medium" }, fallback);
}

export function formatDateTime(
  value: string | number | Date | null | undefined,
  fallback = "-",
): string {
  return format(value, { dateStyle: "medium", timeStyle: "short" }, fallback);
}
