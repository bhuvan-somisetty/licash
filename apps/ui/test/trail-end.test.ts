// What an action that ended leaves of its trail (trail-logic.ts): stages and total frozen, how it ended told apart, nothing told late taken in.

import { describe, expect, test } from "bun:test";
import { GETTING_READY, Runs, begin, finish, recap, tell } from "../src/trail-logic";

const told = (labels: string[], id = 1) => labels.reduce((t, label, i) => tell(t, id, label, 1000 + i * 1500), begin(id, 1000) as ReturnType<typeof tell>)!;

describe("finishing a trail", () => {
  test("freezes it with how and when it ended, and the final stage counts", () => {
    const ended = finish(told(["Contacting the hub", "Signing"]), 1, "done", 6000)!;
    expect(ended.end).toEqual({ at: 6000, ending: "done" });
    const shown = recap(ended)!;
    expect(shown.total).toBe("Done in 5.0 s");
    expect(shown.steps.map((s) => [s.label, s.took, s.mark])).toEqual([
      ["Contacting the hub", "1.5 s", "done"],
      ["Signing", "3.5 s", "done"],
    ]);
  });
  test("nothing of it changes after: a stage told late, or ending again", () => {
    const ended = finish(told(["Signing"]), 1, "failed", 4000)!;
    expect(tell(ended, 1, "Late", 9000)).toBe(ended);
    expect(finish(ended, 1, "done", 9000)).toBe(ended);
  });
  test("another action's end is not this one's", () => {
    const trail = told(["Signing"], 2);
    expect(finish(trail, 1, "done", 9000)).toBe(trail);
    expect(finish(null, 1, "done", 9000)).toBeNull();
  });
  test("an action that told no stage leaves nothing", () => {
    expect(finish(begin(1, 0), 1, "done", 500)).toBeNull();
  });
  test("a running trail has no recap", () => {
    expect(recap(told(["Signing"]))).toBeNull();
  });
});

describe("how it ended is said, and no success is implied for a failure", () => {
  const ended = (ending: "done" | "pending" | "failed") => recap(finish(told(["Locking notes", "Sending to the hub"]), 1, ending, 5500)!)!;
  test("done: every step is passed", () => {
    expect(ended("done").steps.map((s) => s.mark)).toEqual(["done", "done"]);
    expect(ended("done").total).toBe("Done in 4.5 s");
  });
  test("pending: the final step is not passed, and the total says so", () => {
    expect(ended("pending").steps.map((s) => s.mark)).toEqual(["done", "pending"]);
    expect(ended("pending").total).toBe("Pending after 4.5 s");
  });
  test("failed: the final step is the one that failed, and the total says so", () => {
    expect(ended("failed").steps.map((s) => s.mark)).toEqual(["done", "failed"]);
    expect(ended("failed").total).toBe("Failed after 4.5 s");
  });
  test("the total is in tenths under ten seconds, else whole seconds", () => {
    const long = recap(finish(told(["Signing"]), 1, "done", 1000 + 65_000)!)!;
    expect(long.total).toBe("Done in 1 min 5 s");
  });
});

describe("what is shown of it", () => {
  test("every stage with its time, the last up to the end", () => {
    const shown = recap(finish(told(["One", "Two", "Three", "Four", "Five"]), 1, "done", 9000)!)!;
    expect(shown.steps.map((s) => s.label)).toEqual(["One", "Two", "Three", "Four", "Five"]);
    expect(shown.steps.map((s) => s.took)).toEqual(["1.5 s", "1.5 s", "1.5 s", "1.5 s", "2.0 s"]);
    expect(shown.total).toBe("Done in 8.0 s");
  });
  test("the time before the first stage is a step of its own, so the steps add up to the total", () => {
    const late = tell(begin(1, 1000), 1, "Contacting the hub", 13_000);
    const shown = recap(finish(late, 1, "done", 18_000)!)!;
    expect(shown.steps.map((s) => [s.label, s.took, s.mark])).toEqual([
      [GETTING_READY, "12 s", "done"],
      ["Contacting the hub", "5.0 s", "done"],
    ]);
    expect(shown.total).toBe("Done in 17 s");
  });
  test("a moment before the first stage is no step of its own", () => {
    const soon = tell(begin(1, 1000), 1, "Signing", 1090);
    expect(recap(finish(soon, 1, "done", 2000)!)!.steps.map((s) => s.label)).toEqual(["Signing"]);
  });
});

describe("how the trail is drawn", () => {
  test("under way, only the stage going on, no list of the ones before it", async () => {
    const text = await Bun.file("src/trail.tsx").text();
    const running = text.slice(text.indexOf("export function Trail("));
    expect(running).not.toContain("<ol");
    expect(running).toContain('data-testid="trail-now"');
  });
  test("once ended, the steps are folded under the total, closed until opened", async () => {
    const text = await Bun.file("src/trail.tsx").text();
    const ended = text.slice(text.indexOf("function Recap("), text.indexOf("export function Trail("));
    expect(ended).toMatch(/<details class="trail-details"[^>]*>\s*<summary[^>]*>[\s\S]*trail-total[\s\S]*<\/summary>\s*<ol class="trail-steps"/);
    expect(ended).not.toMatch(/<details[^>]*\sopen/);
  });
});

describe("how an action says it ended", () => {
  test("a new action starts unsettled, and the end clears it", () => {
    const runs = new Runs();
    const first = runs.start(false);
    runs.settle("pending");
    expect(runs.settled).toBe("pending");
    runs.end(first.id);
    expect(runs.settled).toBeNull();
    runs.start(false);
    expect(runs.settled).toBeNull();
  });
  test("saying it with none under way is nothing, and the next starts clean", () => {
    const runs = new Runs();
    runs.settle("failed");
    expect(runs.settled).toBeNull();
    expect(runs.start(false).fresh).toBe(true);
    expect(runs.settled).toBeNull();
  });
  test("one joining shares the outer action's ending", () => {
    const runs = new Runs();
    runs.start(false);
    runs.start(true);
    runs.settle("failed");
    expect(runs.settled).toBe("failed");
  });
  test("a taken-over action's end does not clear the new one's", () => {
    const runs = new Runs();
    const first = runs.start(false);
    runs.start(false);
    runs.settle("failed");
    expect(runs.end(first.id)).toBe(false);
    expect(runs.settled).toBe("failed");
  });
});

describe("the actions that swallow their failures say them", () => {
  test("each says the ending where it shows the failure, and Send says pending for a payment waiting", async () => {
    for (const file of ["send", "move", "send-coin"]) {
      const text = await Bun.file(`src/${file}.tsx`).text();
      expect(text).toMatch(/settle\("failed"\);\s*set(Failure|Step)/);
      expect(text).toContain("dismiss={dismiss}");
    }
    const send = await Bun.file("src/send.tsx").text();
    expect(send.match(/if \(paid\.state !== "done"\) settle\(paid\.state\)/g)?.length).toBe(2);
    const done = send.slice(send.indexOf('case "done":'));
    expect(done).toContain("<Trail trail={trail}");
  });
});
