// Run with: npm run test:unit
import assert from "node:assert/strict";
import { describe, it } from "node:test";

import { clampPage, pageInfo, pageOffset } from "../../src/lib/pagination.ts";

describe("pageInfo", () => {
  it("describes a middle page", () => {
    assert.deepEqual(pageInfo(2, 50, 986), {
      page: 2,
      pageSize: 50,
      total: 986,
      totalPages: 20,
      from: 51,
      to: 100,
      hasPrevious: true,
      hasNext: true,
    });
  });

  it("describes the last partial page", () => {
    const info = pageInfo(20, 50, 986);
    assert.equal(info.from, 951);
    assert.equal(info.to, 986);
    assert.equal(info.hasNext, false);
  });

  it("handles an empty dataset", () => {
    const info = pageInfo(1, 50, 0);
    assert.equal(info.totalPages, 0);
    assert.equal(info.from, 0);
    assert.equal(info.to, 0);
    assert.equal(info.hasNext, false);
  });

  it("clamps a page past the end after filters shrink the dataset", () => {
    assert.equal(clampPage(9, 50, 120), 3);
    assert.equal(clampPage(0, 50, 120), 1);
  });
});

describe("pageOffset", () => {
  it("maps 1-based pages to offsets", () => {
    assert.equal(pageOffset(1, 50), 0);
    assert.equal(pageOffset(3, 25), 50);
  });
});
