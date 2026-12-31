import type { Metadata } from "next";
import { cookies, headers } from "next/headers";
// Carlito is the brand typeface: bundle it (Fontsource) so it actually
// loads on every install instead of silently falling back.
import "@fontsource/carlito/400.css";
import "@fontsource/carlito/700.css";
import "./globals.css";
import { AuthProvider } from "@/lib/auth-context";
import { LOCALE_COOKIE, localeDirection, resolveLocale } from "@/i18n/locale";
import { THEME_INIT_SCRIPT } from "@/lib/theme";

export const metadata: Metadata = {
  title: "Sampati — Community Edition",
  description: "Open-core compliance automation, India first (VayuX Systems LLP).",
};

export default async function RootLayout({ children }: { children: React.ReactNode }) {
  // Resolve server-side (cookie, then Accept-Language) so the first render
  // already carries the right lang/dir with no hydration mismatch.
  const [cookieStore, headerStore] = await Promise.all([cookies(), headers()]);
  const locale = resolveLocale({
    cookieLocale: cookieStore.get(LOCALE_COOKIE)?.value,
    acceptLanguage: headerStore.get("accept-language"),
  });
  return (
    <html lang={locale} dir={localeDirection(locale)} suppressHydrationWarning>
      <head>
        {/* Stamp the saved/OS theme before first paint: no light flash. */}
        <script
          nonce={headerStore.get("x-nonce") ?? undefined}
          dangerouslySetInnerHTML={{ __html: THEME_INIT_SCRIPT }}
        />
      </head>
      <body className="font-sans antialiased">
        <AuthProvider>{children}</AuthProvider>
      </body>
    </html>
  );
}
