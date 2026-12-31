"use client";

import React from "react";
import { ChevronLeft, ChevronRight } from "lucide-react";
import { t } from "@/i18n";
import { pageInfo } from "@/lib/pagination";

interface PaginationControlsProps {
  page: number;
  pageSize: number;
  total: number;
  onPageChange: (page: number) => void;
  onPageSizeChange?: (pageSize: number) => void;
  pageSizeOptions?: number[];
}

/** Previous/next pager for server-paginated lists. Renders nothing when
 * everything fits on one page and no page-size choice is offered. */
export function PaginationControls({
  page,
  pageSize,
  total,
  onPageChange,
  onPageSizeChange,
  pageSizeOptions = [25, 50, 100],
}: PaginationControlsProps) {
  const info = pageInfo(page, pageSize, total);
  if (info.totalPages <= 1 && !onPageSizeChange) return null;
  const fill = (key: string, values: Record<string, number>) =>
    t(key).replace(/\{(\w+)\}/g, (_, name: string) => String(values[name] ?? ""));
  return (
    <nav
      aria-label={t("pagination.label")}
      className="mt-4 flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-line bg-card px-4 py-3 text-sm shadow-card"
    >
      <span aria-live="polite" className="tabular-nums text-muted">
        {fill("pagination.showing", { from: info.from, to: info.to, total: info.total })}
        {info.totalPages > 1 &&
          ` · ${fill("pagination.pageOf", { page: info.page, totalPages: info.totalPages })}`}
      </span>
      <div className="flex items-center gap-2">
        {onPageSizeChange && (
          <label className="flex items-center gap-1.5 text-xs font-medium text-muted">
            {t("pagination.perPage")}
            <select
              aria-label={t("pagination.perPageLabel")}
              value={pageSize}
              onChange={(e) => onPageSizeChange(Number(e.target.value))}
              className="rounded-lg border border-line-strong bg-card px-2 py-1.5 text-sm font-medium text-primary"
            >
              {pageSizeOptions.map((size) => (
                <option key={size} value={size}>
                  {size}
                </option>
              ))}
            </select>
          </label>
        )}
        <button
          type="button"
          disabled={!info.hasPrevious}
          onClick={() => onPageChange(info.page - 1)}
          className="inline-flex items-center gap-1 rounded-lg border border-line-strong px-3 py-1.5 text-xs font-semibold text-primary transition hover:bg-surface-muted disabled:cursor-not-allowed disabled:opacity-40"
        >
          <ChevronLeft className="h-3.5 w-3.5" aria-hidden="true" />
          {t("pagination.previous")}
        </button>
        <button
          type="button"
          disabled={!info.hasNext}
          onClick={() => onPageChange(info.page + 1)}
          className="inline-flex items-center gap-1 rounded-lg border border-line-strong px-3 py-1.5 text-xs font-semibold text-primary transition hover:bg-surface-muted disabled:cursor-not-allowed disabled:opacity-40"
        >
          {t("pagination.next")}
          <ChevronRight className="h-3.5 w-3.5" aria-hidden="true" />
        </button>
      </div>
    </nav>
  );
}
