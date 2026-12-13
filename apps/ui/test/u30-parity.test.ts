// U30: a vault whose funded notes are not received yet cannot be closed: it waits and says so,
// and the core's refusal is said in plain words (Format.kt `closeFailure`, Funding.kt `notesPending`).

import { describe, expect, test } from "bun:test";
import type { Contract } from "../src/types";
import { CLOSE_TOO_LATE, NOTES_UNRECEIVED, RESTORED_CLOSE_SAYS, closeFailure, endedSays, notesPending } from "../src/vault-logic";

const REFUSAL = "the notes she funded it with are not received yet: closed early, they would be lost";
const vault = (over: Partial<Contract>): Contract => ({ funded: 0, funded_received: false, ...over }) as Contract;

describe("the core's refusal to close", () => {
  test("is said as to wait, however it is worded around", () => {
    for (const reason of [REFUSAL, `Couldn't close it: ${REFUSAL}`, REFUSAL.toUpperCase(), `hub.example: ${REFUSAL}`]) {
      expect(closeFailure(reason)).toBe(NOTES_UNRECEIVED);
    }
    expect(NOTES_UNRECEIVED).toBe("Still receiving what you funded this contract with. Try closing it again in a moment.");
  });
  test("no other reason is taken for it", () => {
    expect(closeFailure("its F is not buried in the chain yet")).toBe("its F is not buried in the chain yet");
    expect(closeFailure("")).toBe("");
    expect(closeFailure("the notes are lost")).toBe("the notes are lost");
  });
});

describe("the core's refusal to close a contract restored from a backup", () => {
  const refusal = "Restored backup: check that no other copy closed this contract with the hub or started its recovery before confirming the backup unused (CLI: --confirm-unused).";
  test("is said in plain words, however it is worded around", () => {
    for (const reason of [refusal, `Couldn't close it: ${refusal}`]) expect(closeFailure(reason)).toBe(RESTORED_CLOSE_SAYS);
    expect(RESTORED_CLOSE_SAYS).toContain("no other copy");
    expect(closeFailure("past its close: the hub's default pays her reserve")).toBe("past its close: the hub's default pays her reserve");
  });
  test("is Android's words, and the view asks again confirming it, never before", async () => {
    const kotlin = await Bun.file("../mobile/android/app/src/main/kotlin/org/licash/wallet/Format.kt").text();
    expect(kotlin).toContain(RESTORED_CLOSE_SAYS);
    const view = await Bun.file("src/vaults.tsx").text();
    expect(view).toContain("{ id: c.id, confirm_unused: true } : { id: c.id }");
  });
});

describe("the core's refusal to close too near the end", () => {
  test("is said plainly with what to do, however it is worded around", () => {
    const refusal = "too near the end of this contract to close it with the hub";
    for (const reason of [refusal, `Couldn't close it: ${refusal.toUpperCase()}`]) expect(closeFailure(reason)).toBe(CLOSE_TOO_LATE);
    expect(CLOSE_TOO_LATE).toContain("Cash out");
    expect(CLOSE_TOO_LATE).not.toMatch(/fold|force|claim/);
  });
  test("an ending contract offers cashing out what is held, or says its reserve returns by itself", () => {
    expect(endedSays(185_679)).toContain("not protected");
    expect(endedSays(185_679)).toContain("cash out");
    expect(endedSays(0)).toBe("Its protection has ended. Your reserve comes back by itself.");
    expect(endedSays(1) + endedSays(0)).not.toMatch(/fold|force|claim/);
  });
});

describe("a vault whose funded notes are not in the balance", () => {
  test("waits to be closed while they are funded and not recorded as received", () => {
    expect(notesPending(vault({ funded: 20_000, funded_received: false }))).toBe(true);
  });
  test("does not once received, or when it was funded with none", () => {
    expect(notesPending(vault({ funded: 20_000, funded_received: true }))).toBe(false);
    expect(notesPending(vault({ funded: 0, funded_received: false }))).toBe(false);
  });
});
