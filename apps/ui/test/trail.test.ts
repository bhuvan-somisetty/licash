// What a long action tells while it goes on (trail-logic.ts): the stages the core reports, in order, each with how long it took.

import { describe, expect, test } from "bun:test";
import { RECENT, Runs, begin, elapsedWords, seen, tell, tookWords } from "../src/trail-logic";

const told = (labels: string[], id = 1) => labels.reduce((t, label, i) => tell(t, id, label, 1000 + i * 1500), begin(id, 1000) as ReturnType<typeof tell>)!;

describe("the stages told", () => {
  test("none before the core tells one, nothing made up", () => {
    expect(seen(begin(1, 0))).toEqual({ now: null, before: [] });
  });
  test("the latest is under way, the ones before it done, oldest first", () => {
    const shown = seen(told(["Contacting the hub", "Locking notes"]));
    expect(shown.now).toBe("Locking notes");
    expect(shown.before).toEqual([{ at: 1000, label: "Contacting the hub", took: "1.5 s" }]);
  });
  test("only the last few done stay, each with the time up to the next", () => {
    const shown = seen(told(["One", "Two", "Three", "Four", "Five"]));
    expect(shown.now).toBe("Five");
    expect(shown.before.map((s) => s.label)).toEqual(["Two", "Three", "Four"].slice(-RECENT));
    expect(shown.before.every((s) => s.took === "1.5 s")).toBe(true);
  });
  test("the same stage told again, or an empty one, changes nothing", () => {
    const trail = told(["Signing"]);
    expect(tell(trail, 1, "Signing", 5000)).toBe(trail);
    expect(tell(trail, 1, "  ", 5000)).toBe(trail);
    expect(tell(trail, 1, "  Sending  ", 5000)!.stages[1]!.label).toBe("Sending");
  });
  test("a stage told late by another action, or after the end, is dropped", () => {
    const trail = told(["Signing"], 2);
    expect(tell(trail, 1, "Late", 9000)).toBe(trail);
    expect(tell(null, 2, "Late", 9000)).toBeNull();
  });
});

describe("which action is under way", () => {
  test("a new one takes over: the old one's stages and end then count for nothing", () => {
    const runs = new Runs();
    const first = runs.start(false);
    const second = runs.start(false);
    expect(second).toEqual({ id: second.id, fresh: true });
    expect(second.id).not.toBe(first.id);
    let trail = tell(begin(second.id, 0), first.id, "Late", 10);
    expect(trail!.stages).toEqual([]);
    expect(runs.end(first.id)).toBe(false);
    expect(runs.active).toBe(second.id);
    trail = tell(trail, second.id, "Signing", 20);
    expect(trail!.stages.length).toBe(1);
    expect(runs.end(second.id)).toBe(true);
    expect(runs.active).toBeNull();
  });
  test("one joining runs within the one under way, else starts its own", () => {
    const runs = new Runs();
    expect(runs.start(true).fresh).toBe(true);
    const outer = runs.start(false);
    expect(runs.start(true)).toEqual({ id: outer.id, fresh: false });
    expect(runs.end(outer.id)).toBe(true);
    expect(runs.start(true).fresh).toBe(true);
  });
  test("after the end, a late stage is dropped and the next action starts clean", () => {
    const runs = new Runs();
    const first = runs.start(false);
    let trail: ReturnType<typeof tell> = begin(first.id, 0);
    runs.end(first.id);
    trail = null;
    expect(tell(trail, first.id, "Late", 5)).toBeNull();
    const next = runs.start(false);
    expect(tell(begin(next.id, 9), first.id, "Late", 10)!.stages).toEqual([]);
  });
});

describe("the time", () => {
  test("elapsed is whole seconds, then minutes, empty within the first", () => {
    expect(elapsedWords(900)).toBe("");
    expect(elapsedWords(12_400)).toBe("12 s");
    expect(elapsedWords(65_000)).toBe("1 min 5 s");
  });
  test("a stage's time keeps tenths under ten seconds", () => {
    expect(tookWords(400)).toBe("0.4 s");
    expect(tookWords(9_940)).toBe("9.9 s");
    expect(tookWords(12_000)).toBe("12 s");
  });
});

describe("Send tells its calls to the trail", () => {
  test("every call of an action is the trail's core's, only the quiet lookups beside the screen do not", async () => {
    const send = await Bun.file("src/send.tsx").text();
    const direct = send.split("\n").filter((l) => l.includes("wallet.call"));
    expect(direct.map((l) => /"(\w+)"/.exec(l)![1])).toEqual(["payout_range", "contact_of"]);
    expect(send).toContain("const { trail, act, core } = useTrail(wallet)");
  });
});
