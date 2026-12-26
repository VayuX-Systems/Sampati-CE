import Link from "next/link";

export default function NotFound() {
  return (
    <main className="flex min-h-screen items-center justify-center bg-[#f6f8fb] px-4">
      <div className="max-w-md rounded-2xl border border-slate-200 bg-white p-8 text-center shadow-sm">
        <div className="text-4xl font-bold text-navy-600">404</div>
        <h1 className="mt-2 text-lg font-bold text-navy-900">Page not found</h1>
        <p className="mt-1 text-sm text-slate-500">The requested Sampati view does not exist.</p>
        <Link
          href="/"
          className="mt-5 inline-block rounded-lg bg-navy-600 px-4 py-2 text-sm font-semibold text-white hover:bg-navy-700"
        >
          Return to overview
        </Link>
      </div>
    </main>
  );
}
