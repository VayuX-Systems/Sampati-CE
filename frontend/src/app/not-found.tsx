import Link from "next/link";
import { BrandMark } from "@/components/BrandMark";

export default function NotFound() {
  return (
    <main className="flex min-h-screen items-center justify-center bg-surface px-4">
      <div className="max-w-md rounded-2xl border border-line bg-card p-8 text-center shadow-sm">
        <BrandMark className="mx-auto mb-4 h-11 w-11" tone="auto" />
        <div className="text-4xl font-bold text-primary">404</div>
        <h1 className="mt-2 text-lg font-bold text-primary">Page not found</h1>
        <p className="mt-1 text-sm text-muted">The requested Sampati view does not exist.</p>
        <Link
          href="/"
          className="mt-5 inline-block rounded-lg bg-action px-4 py-2 text-sm font-semibold text-action-text hover:bg-action-hover"
        >
          Return to overview
        </Link>
      </div>
    </main>
  );
}
