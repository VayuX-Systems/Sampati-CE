import type { Metadata } from "next";
import { cookies, headers } from "next/headers";
import "./globals.css";
import { AuthProvider } from "@/lib/auth-context";
import { LOCALE_COOKIE, localeDirection, resolveLocale } from "@/i18n/locale";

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
    <html lang={locale} dir={localeDirection(locale)}>
      <body className="font-sans antialiased">
        <AuthProvider>{children}</AuthProvider>
      </body>
    </html>
  );
}
