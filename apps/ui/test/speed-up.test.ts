// Speeding up a pending send or a refund on its way: when it is offered, what the quote shows and how it ended.

import { describe, expect, test } from "bun:test";
import { SPEED_UP_FINAL, SPEED_UP_SAYS, canSpeedUp, replacesLine, speedUpOutcome, speedUpRows } from "../src/speed-up-logic";
import type { Activity, SpeedUpQuote } from "../src/types";
import { history } from "./fixtures";

const line = (more: Partial<Activity>): Activity => ({ ...history[0]!, ...more });
const quote: SpeedUpQuote = { amount: 118_800, fee: 2_400, paid_fee: 1_200, fee_rate: 12.5 };

describe("what can be sped up", () => {
  test("a coin sent onchain that no block has taken", () => {
    expect(canSpeedUp(line({ kind: "sent_onchain", state: "pending" }))).toBe(true);
    expect(canSpeedUp(line({ kind: "sent_onchain", state: "done" }))).toBe(false);
    expect(canSpeedUp(line({ kind: "sent_onchain", state: "failed" }))).toBe(false);
  });
  test("a deposit's refund on its way, not one that came back or a move that failed otherwise", () => {
    const refund = (detail: string) => line({ kind: "moved", state: "failed", detail });
    expect(canSpeedUp(refund(`refund ${"ab".repeat(32)} on its way`))).toBe(true);
    expect(canSpeedUp(refund("refunded in block 800000"))).toBe(false);
    expect(canSpeedUp(refund("The hub could not take it"))).toBe(false);
    expect(canSpeedUp(line({ kind: "moved", state: "pending", detail: "" }))).toBe(false);
  });
  test("nothing else", () => {
    for (const kind of ["sent", "payout", "onchain", "lightning", "swap", "contract"] as const) {
      expect(canSpeedUp(line({ kind, state: "pending", detail: `refund ab on its way` }))).toBe(false);
    }
  });
});

describe("its quote", () => {
  test("shows the fee now, the new fee and what arrives, in that order", () => {
    expect(speedUpRows(quote)).toEqual([
      { label: "Fee now", value: "1,200 sat", tag: "speed-up-now" },
      { label: "New fee", value: "2,400 sat", tag: "speed-up-fee" },
      { label: "Arrives", value: "118,800 sat", tag: "speed-up-arrives" },
    ]);
  });
  test("adds its rate in advanced mode only", () => {
    expect(speedUpRows(quote, true).at(-1)).toEqual({ label: "Fee rate", value: "12.5 sat/vB", tag: "speed-up-rate" });
    expect(speedUpRows(quote, true)).toHaveLength(4);
  });
  test("says it is safe to wait and what the fee is taken from", () => {
    expect(SPEED_UP_SAYS).toContain("Nothing is at risk if you wait");
    expect(SPEED_UP_FINAL).toBe("The higher fee is taken from the amount, not added to it.");
  });
});

describe("how it ended", () => {
  test("done once the network took it, under way (not a failure) before", () => {
    expect(speedUpOutcome({ txid: "cd".repeat(32), sent: true }).mark).toBe("done");
    const waiting = speedUpOutcome({ txid: "cd".repeat(32), sent: false });
    expect(waiting.mark).toBe("waiting");
    expect(waiting.line).toContain("tries again on its own");
  });
  test("a sped up send is a line under a new id; a refund keeps its deposit's", () => {
    expect(replacesLine({ kind: "sent_onchain" })).toBe(true);
    expect(replacesLine({ kind: "moved" })).toBe(false);
  });
});
