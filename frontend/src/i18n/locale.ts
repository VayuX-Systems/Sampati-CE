/**
 * Locale plumbing for the dashboard.
 *
 * Sampati is not tied to one country's language: any well-formed BCP 47
 * locale may be selected (persisted in a non-sensitive cookie) or negotiated
 * from the browser's Accept-Language header. The resolved locale drives
 * `<html lang>` / `dir` and Intl date/number formatting immediately.
 *
 * Message catalogues are registered per locale in `index.ts`. English (`en`)
 * is the source of truth and currently the only shipped catalogue; a locale
 * without a catalogue (or a key missing from one) falls back to English
 * strings — never a raw key, never blank, never a crash. Adding a language
 * means adding `src/i18n/<locale>.json` and registering it in `index.ts`;
 * translations should be reviewed by a speaker of that language before being
 * described as supported.
 */

export const DEFAULT_LOCALE = "en";
export const LOCALE_COOKIE = "sampati_locale";

/** Locales with a shipped message catalogue. */
export const CATALOGUE_LOCALES = ["en"] as const;

const RTL_LANGUAGES = new Set(["ar", "ckb", "dv", "fa", "ha", "he", "ks", "ku", "ps", "sd", "ug", "ur", "yi"]);

/** Canonical BCP 47 tag, or null when the input is not a usable locale. */
export function canonicalLocale(raw: string | null | undefined): string | null {
  if (!raw) return null;
  const trimmed = raw.trim();
  if (!trimmed || trimmed === "*") return null;
  try {
    const [canonical] = Intl.getCanonicalLocales(trimmed);
    return canonical ?? null;
  } catch {
    return null;
  }
}

/**
 * Resolution order: explicit user selection (cookie) -> Accept-Language
 * negotiation (highest quality first) -> English.
 */
export function resolveLocale(input: {
  cookieLocale?: string | null;
  acceptLanguage?: string | null;
}): string {
  const fromCookie = canonicalLocale(input.cookieLocale);
  if (fromCookie) return fromCookie;

  if (input.acceptLanguage) {
    const candidates = input.acceptLanguage
      .split(",")
      .map((part) => {
        const [tag, ...params] = part.trim().split(";");
        const q = params
          .map((p) => p.trim())
          .find((p) => p.startsWith("q="));
        const quality = q ? Number.parseFloat(q.slice(2)) : 1;
        return { tag: tag.trim(), quality: Number.isFinite(quality) ? quality : 0 };
      })
      .filter((c) => c.quality > 0)
      .sort((a, b) => b.quality - a.quality);
    for (const candidate of candidates) {
      const canonical = canonicalLocale(candidate.tag);
      if (canonical) return canonical;
    }
  }
  return DEFAULT_LOCALE;
}

export function localeDirection(locale: string): "ltr" | "rtl" {
  const language = locale.split("-")[0]?.toLowerCase() ?? "";
  return RTL_LANGUAGES.has(language) ? "rtl" : "ltr";
}

export type MessageCatalogue = { [key: string]: string | MessageCatalogue };

function lookup(catalogue: MessageCatalogue | undefined, path: string): string | null {
  let current: string | MessageCatalogue | undefined = catalogue;
  for (const part of path.split(".")) {
    if (current && typeof current === "object" && part in current) {
      current = current[part];
    } else {
      return null;
    }
  }
  return typeof current === "string" ? current : null;
}

/**
 * Translate `path` for `locale`, falling back to the English catalogue when
 * the locale has no catalogue or the key is missing from it. A key missing
 * everywhere returns an empty string rather than leaking the raw key.
 */
export function translateWith(
  catalogues: Record<string, MessageCatalogue>,
  locale: string,
  path: string,
): string {
  const language = locale.split("-")[0]?.toLowerCase() ?? DEFAULT_LOCALE;
  return (
    lookup(catalogues[locale], path) ??
    lookup(catalogues[language], path) ??
    lookup(catalogues[DEFAULT_LOCALE], path) ??
    ""
  );
}

export function formatDateTime(locale: string, value: Date | string | number): string {
  return new Intl.DateTimeFormat(locale, { dateStyle: "medium", timeStyle: "short" }).format(
    new Date(value),
  );
}

export function formatNumber(locale: string, value: number): string {
  return new Intl.NumberFormat(locale).format(value);
}

/** Locale the server rendered into `<html lang>` (client components). */
export function currentLocale(): string {
  if (typeof document !== "undefined" && document.documentElement.lang) {
    return document.documentElement.lang;
  }
  return DEFAULT_LOCALE;
}
