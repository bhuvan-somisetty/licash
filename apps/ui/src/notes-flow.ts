// The notes a line of the history spent and made, drawn (Flow.kt): each a bar
// as long as its amount's bits (a note twice as large, a step longer), those
// spent on the left, those made on the right by whom they went to. The
// numbers and the words are here; the drawing is notes-flow.tsx.

import type { Activity, NotesOf } from "./types";

export type PaidTo = NotesOf["paid"][number]["to"];

/** Notes made for one part of a payment, in msat: `to` whom, or the wallet's (`null`, as received). */
export interface Bucket {
  to: PaidTo | null;
  amount: number;
  notes: number[];
}

/** The notes spent, and those made, by whom they went to: in msat. */
export interface Flow {
  spent: number[];
  out: Bucket[];
}

/** The bits of `amount`: 1 for 1 msat, 10 for 1 sat (1,000 msat), 13 for 4,096 msat. */
export const bits = (amount: number): number => (amount < 1 ? 0 : Math.floor(Math.log2(amount)) + 1);

const ORDER: PaidTo[] = ["payee", "itself", "hub", "kept"];

/** What `notes` spent and made, drawn: the parts paid, payee first; or, none paid (as received), the notes made the wallet's. The hub's fee is one bar, not notes. Nothing to draw, null. */
export function flowOf(notes: NotesOf): Flow | null {
  const spent = notes.spent.map((n) => n.amount_msat);
  // The note paid to the wallet itself is among those it made: drawn once, as that part, not again as kept.
  const kept = notes.made.map((n) => n.amount_msat);
  const own = notes.paid.find((p) => p.to === "itself");
  const at = own ? kept.indexOf(own.amount_msat) : -1;
  if (at >= 0) kept.splice(at, 1);
  const paid = notes.paid
    .filter((p) => p.amount_msat > 0)
    .sort((a, b) => ORDER.indexOf(a.to) - ORDER.indexOf(b.to))
    // A part paid is one note, the wallet's own change are those it made, the hub's fee none.
    .map((p): Bucket => ({ to: p.to, amount: p.amount_msat, notes: p.to === "kept" ? kept : p.to === "hub" ? [] : [p.amount_msat] }));
  const out = paid.length ? paid : notes.made.length ? [{ to: null, amount: notes.made.reduce((s, n) => s + n.amount_msat, 0), notes: notes.made.map((n) => n.amount_msat) }] : [];
  return spent.length === 0 && out.length === 0 ? null : { spent, out };
}

const notesWord = (count: number): string => (count === 1 ? "1 note" : `${count} notes`);

/** How many notes `flow` spent and made, not to count its bars: `41 notes in, 22 out (3 kept).` (kept: the wallet's change; the hub's fee is no notes), or, none spent, `2 notes made.` (Flow.kt `inAndOut`). */
export function inAndOut(flow: Flow): string {
  const out = flow.out.reduce((s, b) => s + b.notes.length, 0);
  if (flow.spent.length === 0) return `${notesWord(out)} made.`;
  const kept = flow.out.filter((b) => b.to === "kept").reduce((s, b) => s + b.notes.length, 0);
  return `${notesWord(flow.spent.length)} in, ${out} out${kept > 0 ? ` (${kept} kept).` : "."}`;
}

/** Where notes of none spent came from, in words. */
export function from(kind: Activity["kind"]): string {
  switch (kind) {
    case "moved":
    case "funded":
    case "onchain":
      return "From onchain";
    case "invoice":
      return "Over Lightning";
    case "swap":
      return "From the provider";
    default:
      return "From the payer";
  }
}

/** Whom a part went to, in a word: a heading of the drawing. */
export function shortTo(kind: Activity["kind"], to: PaidTo | null): string {
  switch (to) {
    case "payee":
      return kind === "lightning" ? "Invoice" : kind === "payout" || kind === "swap" ? "Provider" : "Payee";
    case "itself":
      return "This wallet";
    case "hub":
      return "Hub fee";
    case "kept":
      return "Kept";
    default:
      return "Yours";
  }
}

/** Whom the notes of a part went to, in a word: as `shortTo`, but a Lightning payment's notes went to its provider, not to the invoice (that is `onwardOf`). */
export const notesTo = (kind: Activity["kind"], to: PaidTo | null): string => (kind === "lightning" && to === "payee" ? "Provider" : shortTo(kind, to));

/** `12,345.600`, `150.000`: `amount` msat in sat with three decimals always, so amounts drawn together compare by length. */
export function fixed(amount: number): string {
  const whole = Math.floor(amount / 1000);
  return `${whole.toLocaleString("en-US")}.${String(Math.round(amount % 1000)).padStart(3, "0")}`;
}

/** `text` in runs, the three decimals of each amount in it flagged small (Flow.kt `smallDecimals`). */
export function decimalRuns(text: string): { text: string; small: boolean }[] {
  const runs: { text: string; small: boolean }[] = [];
  let done = 0;
  for (const found of text.matchAll(/\d(\.\d{3})(?!\d)/g)) {
    const at = found.index + 1;
    if (at > done) runs.push({ text: text.slice(done, at), small: false });
    runs.push({ text: found[1]!, small: true });
    done = at + 4;
  }
  if (done < text.length) runs.push({ text: text.slice(done), small: false });
  return runs;
}

/** The drawing's heading over what was spent. */
export const spentHeading = (flow: Flow, kind: Activity["kind"]): string => (flow.spent.length === 0 ? from(kind) : `Spent · ${fixed(flow.spent.reduce((s, n) => s + n, 0))} sat`);

/** What a Lightning payment's provider did with the notes it got: paid the invoice `invoice`, kept `fee` msat. */
export interface Onward {
  invoice: number;
  fee: number;
}

/** The rows of `onward`, as drawn: the invoice paid, and the provider's fee if it kept any. */
export function onwardLines(onward: Onward): [string, number][] {
  return onward.fee > 0 ? [["Invoice", onward.invoice], ["Provider fee", onward.fee]] : [["Invoice", onward.invoice]];
}

/** For a Lightning payment done: the notes its provider got (the invoice's amount and its own fee) as the invoice paid and the fee kept. Null for any other, or if what the provider got is less than the invoice asked. */
export function onwardOf(activity: Pick<Activity, "kind" | "state" | "amount_msat">, flow: Flow): Onward | null {
  if (activity.kind !== "lightning" || activity.state !== "done" || activity.amount_msat <= 0) return null;
  const got = flow.out.find((b) => b.to === "payee")?.amount ?? 0;
  return got >= activity.amount_msat ? { invoice: activity.amount_msat, fee: got - activity.amount_msat } : null;
}

// The drawing's measures, in the units of its own box (Flow.kt: dp).
export const ROW = 22;
export const BAR = 14;
export const HEAD = 22;
export const LABEL = 64;
export const WIDTH = 360;
export const INDENT = 12;

/** A bar's length for `amount`, the longest of `flow` filling `longest` (at least one bit). */
export const barLength = (amount: number, most: number, longest: number): number => (longest * Math.max(bits(amount), 1)) / Math.max(most, 1);

/** The height the drawing needs, and the bar rows on each side; `onward` adds its rows under its part. */
export function sizeOf(flow: Flow, onward: Onward | null = null): { height: number; left: number; right: number; most: number } {
  const shown = flow.out.map((b) => (b.notes.length ? b.notes : [b.amount]));
  const most = Math.max(1, ...flow.spent.map(bits), ...shown.flat().map(bits));
  const left = Math.max(flow.spent.length, 1);
  const right = shown.reduce((s, n) => s + n.length, 0);
  const onwardRows = onward ? onwardLines(onward).length : 0;
  return { height: Math.max(HEAD + ROW * left, HEAD * shown.length + ROW * (right + onwardRows)), left, right, most };
}

/** `text` cut with an ellipsis to fit `width` units at about `em` units a character. */
export function fit(text: string, width: number, em = 5.6): string {
  const room = Math.floor(width / em);
  if (room <= 0) return "";
  return text.length <= room ? text : `${text.slice(0, Math.max(room - 1, 0))}…`;
}
