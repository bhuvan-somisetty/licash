// What a payout's address gets at least, should fees spike before its claim confirms, as the review says it (send-logic.ts `spikeLeast`).

import { describe, expect, test } from "bun:test";
import { spikeLeast } from "../src/send-logic";
import { payout } from "./fixtures";

describe("a payout's least in a fee spike", () => {
  test("less than the amount is said", () => {
    expect(spikeLeast({ ...payout, amount: 10_000, least_amount: 7_600 })).toBe("At least 7,600 sat arrives");
  });
  test("dust is said as dust", () => {
    expect(spikeLeast({ ...payout, amount: 10_000, least_amount: 330 })).toBe("At least 330 sat arrives");
  });
  test("no less than the amount is not said", () => {
    expect(spikeLeast({ ...payout, amount: 10_000, least_amount: 10_000 })).toBeNull();
  });
});
