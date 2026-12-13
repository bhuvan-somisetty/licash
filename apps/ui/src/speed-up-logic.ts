// Speeding up a coin sent onchain that no block has taken, or a deposit's
// refund on its way: when it is offered, what the quote shows and how it
// ended. The cost is shown first and the person confirms; nothing here asks.

import { sat } from "./format";
import { feeRate } from "./vault-logic";
import type { Activity, CoinSent, SpeedUpQuote } from "./types";

export const SPEED_UP_TITLE = "Speed up";
export const SPEED_UP_SAYS = "A higher fee gets it into a block sooner. Nothing is at risk if you wait instead: it confirms by itself.";
export const SPEED_UP_FINAL = "The higher fee is taken from the amount, not added to it.";

/** Whether the line is a send the network has not taken in a block, or a refund of a deposit on its way: only those can be sped up. */
export function canSpeedUp(a: Pick<Activity, "kind" | "state" | "detail">): boolean {
  if (a.kind === "sent_onchain") return a.state === "pending";
  return a.kind === "moved" && /^refund \S+ on its way$/.test(a.detail);
}

/** What the quote shows, in order: the fee now, the fee after, what arrives, and in advanced mode the rate. */
export function speedUpRows(q: SpeedUpQuote, advanced = false): { label: string; value: string; tag: string }[] {
  const rows = [
    { label: "Fee now", value: sat(q.paid_fee), tag: "speed-up-now" },
    { label: "New fee", value: sat(q.fee), tag: "speed-up-fee" },
    { label: "Arrives", value: sat(q.amount), tag: "speed-up-arrives" },
  ];
  return advanced ? [...rows, { label: "Fee rate", value: feeRate(q.fee_rate), tag: "speed-up-rate" }] : rows;
}

/** How speeding up ended: done, or under way (not a failure) while the network has not taken the new one. */
export function speedUpOutcome(sent: CoinSent): { mark: "done" | "waiting"; title: string; line: string } {
  return sent.sent ? { mark: "done", title: "Sped up", line: "It confirms sooner now." } : { mark: "waiting", title: "Sped up", line: "Bitcoin did not take it yet. The app tries again on its own." };
}

/** Whether a sped up send is a new line of the history: a send's id is its transaction, which a speed up replaces; a refund keeps the deposit's. */
export const replacesLine = (a: Pick<Activity, "kind">): boolean => a.kind === "sent_onchain";
