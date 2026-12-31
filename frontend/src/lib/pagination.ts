// SPDX-License-Identifier: AGPL-3.0-or-later
// Pure pagination maths shared by the findings, controls and evidence
// pages. Pages are 1-based in the UI; the API takes limit/offset.

export interface PageInfo {
  /** 1-based page currently shown. */
  page: number;
  pageSize: number;
  /** Rows matching the filters across the whole dataset. */
  total: number;
  totalPages: number;
  /** 1-based first row on this page, 0 when empty. */
  from: number;
  /** 1-based last row on this page, 0 when empty. */
  to: number;
  hasPrevious: boolean;
  hasNext: boolean;
}

export function pageInfo(page: number, pageSize: number, total: number): PageInfo {
  const size = Math.max(1, Math.floor(pageSize) || 1);
  const safeTotal = Math.max(0, Math.floor(total) || 0);
  const totalPages = safeTotal === 0 ? 0 : Math.ceil(safeTotal / size);
  const safePage = Math.min(Math.max(1, Math.floor(page) || 1), Math.max(1, totalPages));
  const from = safeTotal === 0 ? 0 : (safePage - 1) * size + 1;
  const to = safeTotal === 0 ? 0 : Math.min(safeTotal, safePage * size);
  return {
    page: safePage,
    pageSize: size,
    total: safeTotal,
    totalPages,
    from,
    to,
    hasPrevious: safePage > 1,
    hasNext: totalPages > 0 && safePage < totalPages,
  };
}

/** Offset for a 1-based page. */
export function pageOffset(page: number, pageSize: number): number {
  return Math.max(0, (Math.max(1, page) - 1) * Math.max(1, pageSize));
}

/**
 * After a reload, keep the user on a page that still exists (filters may
 * have shrunk the dataset under them).
 */
export function clampPage(page: number, pageSize: number, total: number): number {
  return pageInfo(page, pageSize, total).page;
}
