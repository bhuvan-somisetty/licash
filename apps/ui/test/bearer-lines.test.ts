import { describe, expect, test } from "bun:test";
import { titleOf } from "../src/activity";
import { OPEN_LOOK_MS, hasWaitingBearer, openLookDue } from "../src/bearer-logic";

describe("a bearer note in the history", () => {
  test("is named, and says so while it waits", () => {
    expect(titleOf({ kind: "bearer", state: "pending" })).toBe("Bearer note, waiting");
    expect(titleOf({ kind: "bearer", state: "done" })).toBe("Bearer note");
    expect(titleOf({ kind: "bearer", state: "failed" })).toBe("Bearer note");
    expect(titleOf({ kind: "sent" })).toBe("Sent");
  });
});

describe("opening Activity looks into a note waiting", () => {
  test("only a waiting note, and not again within thirty seconds", () => {
    expect(hasWaitingBearer([{ kind: "sent", state: "done" }])).toBe(false);
    expect(hasWaitingBearer([{ kind: "bearer", state: "done" }])).toBe(false);
    expect(hasWaitingBearer([{ kind: "sent", state: "done" }, { kind: "bearer", state: "pending" }])).toBe(true);
    expect(openLookDue(null, 5)).toBe(true);
    expect(openLookDue(1_000, 1_000 + OPEN_LOOK_MS - 1)).toBe(false);
    expect(openLookDue(1_000, 1_000 + OPEN_LOOK_MS)).toBe(true);
  });
});
