// U35: the notes of a line of the history, drawn (Flow.kt): what is drawn, said and measured.

import { describe, expect, test } from "bun:test";
import { ROW, bits, barLength, decimalRuns, fit, fixed, flowOf, from, inAndOut, notesTo, onwardLines, onwardOf, shortTo, sizeOf, spentHeading } from "../src/notes-flow";
import type { NoteLine, NotesOf } from "../src/types";

const note = (amount_msat: number): NoteLine => ({ id: `n${amount_msat}`, hub: "https://h", amount_msat, made_by: "x", made_by_itself: true, spent_by: null, known_to_hub: false, gone: false, added_at: 0 });
const paid = (to: NotesOf["paid"][number]["to"], notes_msat: number[]): NotesOf["paid"][number] => ({ to, hub: "https://h", amount_msat: notes_msat.reduce((s, n) => s + n, 0) });

describe("bits", () => {
  test("1 msat is 1, 1 sat is 10, 4,096 msat is 13", () => {
    expect(bits(1)).toBe(1);
    expect(bits(1000)).toBe(10);
    expect(bits(4096)).toBe(13);
    expect(bits(0)).toBe(0);
  });
});

describe("what is drawn", () => {
  test("nothing spent nor made: nothing", () => expect(flowOf({ spent: [], made: [], paid: [] })).toBeNull());
  test("the parts paid, payee first, those of no amount left", () => {
    const flow = flowOf({ spent: [note(8000)], made: [], paid: [paid("kept", [1000]), paid("hub", []), paid("payee", [4000, 2000]), paid("itself", [500])] })!;
    expect(flow.out.map((b) => b.to)).toEqual(["payee", "itself", "kept"]);
    expect(flow.spent).toEqual([8000]);
  });
  test("none paid, as received: the notes made are the wallet's, as one part", () => {
    const flow = flowOf({ spent: [], made: [note(2000), note(1000)], paid: [] })!;
    expect(flow.out).toEqual([{ to: null, amount: 3000, notes: [2000, 1000] }]);
  });
  test("the hub's fee is one bar, not notes, and no note out", () => {
    const flow = flowOf({ spent: [note(8000)], made: [note(1977)], paid: [paid("payee", [6000]), paid("hub", [23]), paid("kept", [1977])] })!;
    expect(flow.out[1]).toEqual({ to: "hub", amount: 23, notes: [] });
    expect(inAndOut(flow)).toBe("1 note in, 2 out (1 kept).");
  });
  test("a payment to itself draws its note once, not again as kept", () => {
    const flow = flowOf({
      spent: [note(164_870_600)],
      made: [note(164_767_499), note(101_101)],
      paid: [paid("itself", [101_101]), paid("hub", [2000]), paid("kept", [164_767_499])],
    })!;
    expect(flow.out.map((b) => b.notes)).toEqual([[101_101], [], [164_767_499]]);
    expect(inAndOut(flow)).toBe("1 note in, 2 out (1 kept).");
  });
  test("spent and none made yet is drawn", () => expect(flowOf({ spent: [note(1000)], made: [], paid: [] })).toEqual({ spent: [1000], out: [] }));
});

describe("what is said", () => {
  test("in and out, with those kept", () => {
    const flow = flowOf({ spent: [note(8000), note(1000)], made: [note(2000), note(1000)], paid: [paid("payee", [4000]), paid("kept", [2000, 1000]), paid("itself", [500])] })!;
    expect(inAndOut(flow)).toBe("2 notes in, 4 out (2 kept).");
  });
  test("none kept, one in", () => expect(inAndOut(flowOf({ spent: [note(8000)], made: [], paid: [paid("payee", [8000])] })!)).toBe("1 note in, 1 out."));
  test("none spent: made", () => {
    expect(inAndOut(flowOf({ spent: [], made: [note(2000)], paid: [] })!)).toBe("1 note made.");
    expect(inAndOut(flowOf({ spent: [], made: [note(2000), note(1000)], paid: [] })!)).toBe("2 notes made.");
  });
  test("whom a part went to, by the kind of the line", () => {
    expect(shortTo("lightning", "payee")).toBe("Invoice");
    expect(shortTo("payout", "payee")).toBe("Provider");
    expect(shortTo("swap", "payee")).toBe("Provider");
    expect(shortTo("sent", "payee")).toBe("Payee");
    expect(shortTo("sent", "itself")).toBe("This wallet");
    expect(shortTo("sent", "hub")).toBe("Hub fee");
    expect(shortTo("sent", "kept")).toBe("Kept");
    expect(shortTo("received", null)).toBe("Yours");
  });
  test("where none spent came from", () => {
    expect(from("onchain")).toBe("From onchain");
    expect(from("invoice")).toBe("Over Lightning");
    expect(from("swap")).toBe("From the provider");
    expect(from("received")).toBe("From the payer");
    expect(spentHeading({ spent: [], out: [] }, "invoice")).toBe("Over Lightning");
    expect(spentHeading({ spent: [1000, 2000], out: [] }, "sent")).toStartWith("Spent");
  });
});

describe("decimals drawn", () => {
  test("three decimals always, whole amounts too, so amounts drawn together compare", () => {
    expect(fixed(150_000)).toBe("150.000");
    expect(fixed(151_250)).toBe("151.250");
    expect(fixed(1_234_567_500)).toBe("1,234,567.500");
    expect(fixed(1)).toBe("0.001");
  });
  test("the decimals of each amount in a text are the small runs", () => {
    expect(decimalRuns("Provider · 151.250 sat")).toEqual([
      { text: "Provider · 151", small: false },
      { text: ".250", small: true },
      { text: " sat", small: false },
    ]);
    expect(decimalRuns("12,345.600")).toEqual([
      { text: "12,345", small: false },
      { text: ".600", small: true },
    ]);
    expect(decimalRuns("Spent · 1.000 sat, 2.500")).toEqual([
      { text: "Spent · 1", small: false },
      { text: ".000", small: true },
      { text: " sat, 2", small: false },
      { text: ".500", small: true },
    ]);
    expect(decimalRuns("2 notes in, 1 out.")).toEqual([{ text: "2 notes in, 1 out.", small: false }]);
    expect(decimalRuns("")).toEqual([]);
  });
  test("the spent heading says its total with three decimals", () => {
    expect(spentHeading({ spent: [150_000, 1_250], out: [] }, "lightning")).toBe("Spent · 151.250 sat");
  });
});

describe("a Lightning payment passed on by its provider", () => {
  const lightning = { kind: "lightning" as const, state: "done" as const, amount_msat: 150_000 };
  const flow = flowOf({ spent: [note(262_144)], made: [note(110_000)], paid: [paid("payee", [151_250]), paid("hub", [1_000]), paid("kept", [110_000])] })!;
  test("the notes went to the provider, not to the invoice", () => {
    expect(notesTo("lightning", "payee")).toBe("Provider");
    expect(notesTo("lightning", "hub")).toBe("Hub fee");
    expect(notesTo("sent", "payee")).toBe("Payee");
    expect(shortTo("lightning", "payee")).toBe("Invoice");
  });
  test("done: the invoice's amount and the provider's fee, apart", () => {
    const onward = onwardOf(lightning, flow)!;
    expect(onward).toEqual({ invoice: 150_000, fee: 1_250 });
    expect(onwardLines(onward)).toEqual([["Invoice", 150_000], ["Provider fee", 1_250]]);
  });
  test("a provider that kept no fee: the invoice alone", () => {
    const exact = flowOf({ spent: [note(262_144)], made: [], paid: [paid("payee", [150_000])] })!;
    expect(onwardLines(onwardOf(lightning, exact)!)).toEqual([["Invoice", 150_000]]);
  });
  test("pending, failed, another kind, or less got than asked: no continuation", () => {
    expect(onwardOf({ ...lightning, state: "pending" }, flow)).toBeNull();
    expect(onwardOf({ ...lightning, state: "failed" }, flow)).toBeNull();
    expect(onwardOf({ ...lightning, kind: "sent" }, flow)).toBeNull();
    expect(onwardOf({ ...lightning, amount_msat: 200_000 }, flow)).toBeNull();
    expect(onwardOf(lightning, flowOf({ spent: [note(1000)], made: [], paid: [paid("kept", [1000])] })!)).toBeNull();
  });
  test("its rows make the drawing taller, and the notes it counts are the same", () => {
    const plain = sizeOf(flow);
    const taller = sizeOf(flow, onwardOf(lightning, flow));
    expect(taller.height).toBe(plain.height + 2 * ROW);
    expect(taller.right).toBe(plain.right);
    expect(inAndOut(flow)).toBe("1 note in, 2 out (1 kept).");
  });
});

describe("what is measured", () => {
  test("a note twice as large is a step longer, the largest fills", () => {
    expect(barLength(4096, 13, 100)).toBe(100);
    expect(barLength(2048, 13, 100)).toBeLessThan(barLength(4096, 13, 100));
    expect(barLength(0, 13, 100)).toBeGreaterThan(0);
  });
  test("tall enough for the longer side", () => {
    const one = sizeOf({ spent: [1000], out: [{ to: "payee", amount: 1000, notes: [1000] }] });
    const many = sizeOf({ spent: [1000], out: [{ to: "payee", amount: 5000, notes: [1000, 1000, 1000, 1000, 1000] }] });
    expect(many.height).toBeGreaterThan(one.height);
    expect(many.right).toBe(5);
  });
  test("a text is cut to its room, none where there is none", () => {
    expect(fit("short", 100)).toBe("short");
    expect(fit("a very long heading indeed", 40).endsWith("…")).toBe(true);
    expect(fit("x", 0)).toBe("");
  });
});
