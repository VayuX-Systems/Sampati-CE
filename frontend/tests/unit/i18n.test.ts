import assert from "node:assert/strict";
import { test } from "node:test";
import {
  LOCALE_COOKIE,
  formatNumber,
  localeDirection,
  resolveLocale,
  translateWith,
} from "../../src/i18n/locale.ts";

const catalogues = {
  en: { nav: { overview: "Overview" }, only: { english: "English only" } },
  hi: { nav: { overview: "अवलोकन" } },
};

test("html lang reflects selected locale", () => {
  assert.equal(resolveLocale({ cookieLocale: "hi-IN" }), "hi-IN");
  assert.equal(resolveLocale({ cookieLocale: "ar-EG" }), "ar-EG");
  assert.equal(localeDirection("ar-EG"), "rtl");
  assert.equal(localeDirection("hi-IN"), "ltr");
});

test("locale selection persists across reload via cookie name", () => {
  // The selector writes this cookie; resolution reads it back on each request.
  assert.equal(LOCALE_COOKIE, "sampati_locale");
  assert.equal(
    resolveLocale({ cookieLocale: "fr", acceptLanguage: "de-DE,de;q=0.9" }),
    "fr",
    "explicit selection wins over Accept-Language",
  );
});

test("accept-language is negotiated by quality", () => {
  assert.equal(
    resolveLocale({ acceptLanguage: "de;q=0.5, hi-IN;q=0.9, en;q=0.1" }),
    "hi-IN",
  );
});

test("unsupported locale falls back to english without error", () => {
  assert.equal(resolveLocale({ cookieLocale: "not a locale!!" }), "en");
  assert.equal(resolveLocale({ acceptLanguage: "!!!" }), "en");
  assert.equal(resolveLocale({}), "en");
  // A well-formed locale without a catalogue still resolves for lang/dir and
  // formatting, while strings fall back to English.
  assert.equal(resolveLocale({ cookieLocale: "mr-IN" }), "mr-IN");
  assert.equal(translateWith(catalogues, "mr-IN", "nav.overview"), "Overview");
});

test("missing translation key falls back to english", () => {
  assert.equal(translateWith(catalogues, "hi", "nav.overview"), "अवलोकन");
  assert.equal(translateWith(catalogues, "hi-IN", "only.english"), "English only");
  assert.equal(translateWith(catalogues, "hi", "no.such.key"), "");
});

test("number formatting uses the resolved locale", () => {
  assert.equal(formatNumber("en-IN", 1234567), "12,34,567");
  assert.equal(formatNumber("en-US", 1234567), "1,234,567");
});
