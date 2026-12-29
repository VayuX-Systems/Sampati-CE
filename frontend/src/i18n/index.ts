import en from "./en.json";
import {
  DEFAULT_LOCALE,
  translateWith,
  type MessageCatalogue,
} from "./locale";

export {
  CATALOGUE_LOCALES,
  DEFAULT_LOCALE,
  LOCALE_COOKIE,
  canonicalLocale,
  formatDateTime,
  formatNumber,
  localeDirection,
  resolveLocale,
} from "./locale";

/**
 * Registered message catalogues. English is the source of truth; add a
 * reviewed `<locale>.json` here to ship another language. Unregistered
 * locales still drive `<html lang>`, direction and Intl formatting, with
 * strings falling back to English (see locale.ts).
 */
const catalogues: Record<string, MessageCatalogue> = {
  en: en as MessageCatalogue,
};

export const messages = en;

export function t(path: string, locale: string = DEFAULT_LOCALE): string {
  return translateWith(catalogues, locale, path);
}
