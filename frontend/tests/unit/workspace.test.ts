import assert from "node:assert/strict";
import { test } from "node:test";
import {
  WORKSPACE_HEADER,
  WORKSPACE_KEY,
  demoSessionEnded,
  enterDemo,
  isDemoMode,
  labelledFileName,
  leaveDemo,
  sessionHeaders,
  type KeyValueStore,
} from "../../src/lib/workspace.ts";

function memoryStore(initial: Record<string, string> = {}): KeyValueStore & { data: Map<string, string> } {
  const data = new Map(Object.entries(initial));
  return {
    data,
    getItem: (k) => data.get(k) ?? null,
    setItem: (k, v) => void data.set(k, v),
    removeItem: (k) => void data.delete(k),
  };
}

test("without a browser store nothing is in demo mode", () => {
  assert.equal(isDemoMode(null), false);
  assert.deepEqual(sessionHeaders(false, null), {});
});

test("the real workspace sends no token header: the cookie is the session", () => {
  const store = memoryStore();
  assert.equal(isDemoMode(store), false);
  assert.deepEqual(sessionHeaders(false, store), {});
});

test("entering the demo only sets the workspace flag, never a token", () => {
  const store = memoryStore();
  enterDemo(store);
  assert.equal(isDemoMode(store), true);
  assert.deepEqual(sessionHeaders(false, store), { [WORKSPACE_HEADER]: "demo" });
  assert.deepEqual([...store.data.keys()], [WORKSPACE_KEY]);
});

test("management calls go to the real workspace even while the demo is open", () => {
  const store = memoryStore();
  enterDemo(store);
  assert.deepEqual(sessionHeaders(true, store), {});
});

test("leaving the demo clears demo state", () => {
  const store = memoryStore();
  enterDemo(store);
  leaveDemo(store);
  assert.equal(isDemoMode(store), false);
  assert.deepEqual(sessionHeaders(false, store), {});
  assert.equal(store.data.size, 0);
});

test("files saved from the demo are labelled", () => {
  assert.equal(labelledFileName("sampati-export-ab12.csv", true), "sampati-DEMO-export-ab12.csv");
  assert.equal(labelledFileName("policy.pdf", true), "DEMO-policy.pdf");
  assert.equal(labelledFileName("sampati-export-ab12.csv", false), "sampati-export-ab12.csv");
});

test("401 and 410 end the demo session, other errors do not", () => {
  assert.equal(demoSessionEnded(401), true);
  assert.equal(demoSessionEnded(410), true);
  assert.equal(demoSessionEnded(403), false);
  assert.equal(demoSessionEnded(500), false);
});
