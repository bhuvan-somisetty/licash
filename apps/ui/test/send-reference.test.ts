import { describe, expect, test } from "bun:test";
import { noteSent } from "../src/send-logic";
import { payQuote, scanned } from "./fixtures";
import type { PayQuote, Scanned } from "../src/types";

describe("the note a payment sends", () => {
  test("a code with a reference sends no typed note, whatever was typed", () => {
    const quote: PayQuote = { ...payQuote, reference: "order-7", memo: "Two coffees" };
    expect(noteSent(quote, "")).toBeNull();
    expect(noteSent(quote, "  hello  ")).toBeNull();
    expect(noteSent(quote, "order-7")).toBeNull();
  });

  test("a code without one sends what was typed, trimmed, or nothing", () => {
    expect(noteSent(payQuote, "  hello  ")).toBe("hello");
    expect(noteSent(payQuote, "   ")).toBeNull();
    const memoOnly: PayQuote = { ...payQuote, memo: "Two coffees" };
    expect(noteSent(memoOnly, "thanks")).toBe("thanks");
  });
});

describe("what the review of a code with a reference shows", () => {
  const send = Bun.file("src/send.tsx").text();

  test("the memo, then the reference, read-only, as text", async () => {
    const source = await send;
    expect(source).toContain('{q.memo ? <Line label="For" value={q.memo} testid="memo" /> : null}');
    expect(source).toContain('{q.reference ? <Line label="Reference" value={q.reference} testid="reference" /> : null}');
    expect(source).not.toContain("dangerouslySetInnerHTML");
  });

  test("the note input is there only without a reference, and pays by the logic's note", async () => {
    const source = await send;
    expect(source).toMatch(/\{q\.reference \? null : \(\s*<Field label="A note for them \(optional\)">/);
    expect(source).toContain("note: noteSent(q, note)");
  });

  test("a payment is limited to the fee of the quote on screen, zero included", async () => {
    const source = await send;
    expect(source).toContain('core.call<Paid>("pay", {');
    expect(source).toContain("max_fee_msat: q.fee_msat });");
    expect(source.match(/"pay", \{/g)).toHaveLength(1);
  });

  test("a hub that keeps no notes is not offered to be paid without the note when the note is the reference", async () => {
    const source = await send;
    expect(source).toContain('const referenced = step.at === "code" && Boolean(step.quote.reference);');
    expect(source).toContain('failure.kind === "note_unkept" && typeof failure.hub === "string" && again && !referenced');
  });

  test("a scanned code's reference and memo go on to the quote", async () => {
    const source = await send;
    expect(source).toContain("reference: scanned.reference, memo: scanned.memo");
  });
});

describe("what the core answers, as the view types it", () => {
  test("a code and a visit may carry a reference and a memo, a quote too", () => {
    const code: Scanned = { type: "code", amount_msat: null, notes: true, reference: "order-7", memo: "Two coffees" };
    const visit: Scanned = { type: "visit", amount_msat: 1000, reference: "order-7" };
    expect(code.type === "code" && code.memo).toBe("Two coffees");
    expect(visit.type === "visit" && visit.reference).toBe("order-7");
    expect(scanned.every((s) => s.type === "code" || s.type === "visit" ? s.reference === undefined && s.memo === undefined : true)).toBe(true);
    expect(payQuote.reference).toBeUndefined();
  });
});
