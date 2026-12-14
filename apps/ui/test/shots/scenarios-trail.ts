// Shot scenarios of the trail of a payment: paying a Lightning invoice tells
// its stages, only the one going on shown while it does; what the trail then
// shows is frozen: done, pending (a payment still going) and failed, the total
// kept, the stages with their times folded under it until opened, nothing made
// to look like success. Built on "details-sent", as scenarios-u6.ts is.

import type { Page } from "playwright";
import type { Scenario } from "./scenarios";
import { scenarios } from "./scenarios";

const HUB = "https://hub.mutinynet.example.org";
const INVOICE = "lnbc200u1pjk3x5ypp5qqqsyqcyq5rqwzqfqqqsyqcyq5rqwzqfqqqsyqcyq5rqwzqfqypqdq5xysxxatsyp3k7enxv4jsxqzjccqpjrzjq0ql5yr2kd3tx0nd4";
const invoice = { hub: HUB, amount_msat: 20_000_000, fee_msat: 3_500_000, description: "Two coffees", provider: { url: "https://swaps.mutinynet.example.org", name: "Swaps", fee_msat: 2_500_000, lock_fee_msat: 1_000_000, refund_blocks: 144 } };
const STAGES = ["Contacting the provider", "Locking notes", "Waiting for the payment"];
const activity = (state: "done" | "pending") => ({ id: "l1", kind: "lightning", amount_msat: 20_000_000, fee_msat: 3_500_000, state, at: Math.floor(Date.now() / 1000), memo: null, detail: null, code: null, from: null });

const sleep = (ms: number) => new Promise((done) => setTimeout(done, ms));

/** A payment that tells its stages, 500 ms apart, then `end`s. */
const paying = (end: () => unknown) => async (_args: Record<string, unknown>, progress?: (label: string) => void) => {
  for (const stage of STAGES) {
    progress?.(stage);
    await sleep(500);
  }
  return end();
};

function over(answer: (args: Record<string, unknown>, progress?: (label: string) => void) => unknown, script: (page: Page) => Promise<void>): Scenario {
  return {
    get state() {
      return scenarios["details-sent"]!.state;
    },
    get answers() {
      return { ...scenarios["details-sent"]!.answers, scanned: { type: "invoice", amount_msat: 20_000_000, description: null }, invoice_offers: [invoice], pay_invoice_via: answer };
    },
    script,
  };
}

const toReview = async (page: Page) => {
  await page.getByTestId("to-send").click();
  await page.getByTestId("pay-to").fill(INVOICE);
  await page.getByTestId("continue").click();
  await page.getByTestId("send-review").waitFor();
};

const total = async (page: Page) => (await page.getByTestId("trail-total").textContent()) ?? "";

/** Under way: the stage going on alone, none of the ones before it. */
async function onlyNow(page: Page) {
  await page.getByTestId("trail-now").filter({ hasText: STAGES[1]! }).waitFor();
  const listed = await page.getByTestId("trail").locator("li").count();
  if (listed) throw new Error(`${listed} stages are listed while the payment is under way`);
}

/** Paid: the trail is still there, its total and its marks, and does not move; the stages are folded away. */
async function frozen(page: Page, ending: "done" | "pending" | "failed", words: RegExp) {
  await page.getByTestId("trail-total").waitFor();
  const first = await total(page);
  if (!words.test(first)) throw new Error(`the total says "${first}"`);
  const ended = await page.getByTestId("trail").getAttribute("data-ending");
  if (ended !== ending) throw new Error(`the trail ended as ${ended}, not ${ending}`);
  await page.waitForTimeout(1500);
  const later = await total(page);
  if (later !== first) throw new Error(`the total moved on, "${first}" then "${later}"`);
  if (await page.getByTestId("trail-now").count()) throw new Error("a stage is still said to be under way");
  if (await page.getByTestId("trail-steps").isVisible()) throw new Error("the stages show before they are asked for");
  const marks = await page.locator(".trail-steps li").evaluateAll((items) => items.map((i) => (i as HTMLElement).dataset.mark));
  const expected = ending === "done" ? ["done", "done", "done"] : ["done", "done", ending];
  if (JSON.stringify(marks) !== JSON.stringify(expected)) throw new Error(`the steps are marked ${marks.join(",")}`);
  if (ending !== "done" && (await page.locator('.trail-steps li[data-mark="done"]:last-child').count())) throw new Error("the final step is checked though the action did not end done");
}

export const scenariosTrail: Record<string, Scenario> = {
  "trail-pay-done": over(paying(() => activity("done")), async (page) => {
    await toReview(page);
    await page.getByTestId("pay").click();
    await onlyNow(page);
    await page.getByTestId("send-done").waitFor();
    await frozen(page, "done", /^Done in \d\.\d s$/);
    await page.getByTestId("trail-dismiss").click();
    if (await page.getByTestId("trail").count()) throw new Error("the trail stays after it is dismissed");
  }),
  "trail-pay-pending": over(paying(() => activity("pending")), async (page) => {
    await toReview(page);
    await page.getByTestId("pay").click();
    await page.getByTestId("send-done").waitFor();
    await frozen(page, "pending", /^Pending after \d\.\d s$/);
  }),
  "trail-pay-failed": over(
    async (_args, progress) => {
      await paying(() => 0)({}, progress);
      throw { kind: "unavailable", message: "The provider did not answer" };
    },
    async (page) => {
      await toReview(page);
      await page.getByTestId("pay").click();
      await page.getByTestId("trail-total").waitFor();
      await frozen(page, "failed", /^Failed after \d\.\d s$/);
      if (await page.getByTestId("send-done").count()) throw new Error("a failed payment is shown as done");
      await page.getByTestId("pay").click();
      await page.waitForFunction(() => document.querySelector('[data-testid="trail"]:not([data-ending])'));
      await page.getByTestId("trail-total").waitFor();
      await frozen(page, "failed", /^Failed after \d\.\d s$/);
    },
  ),
  "trail-pay-opened": over(paying(() => activity("done")), async (page) => {
    await toReview(page);
    await page.getByTestId("pay").click();
    await page.getByTestId("send-done").waitFor();
    await page.getByTestId("trail-toggle").click();
    await page.getByTestId("trail-steps").waitFor();
    const took = await page.locator(".trail-took").allTextContents();
    if (took.length !== STAGES.length || !took.every((t) => /^\d\.\d s$/.test(t))) throw new Error(`the times of the stages are ${took.join(" | ")}`);
  }),
};
