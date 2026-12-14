// What a long action tells while it goes on: the stages the core reports, in
// order, each with when it began. Only what was reported is kept; nothing is
// guessed. An action is told apart by its `id`, so that a stage reported late
// by an earlier action is not taken for the present one's.

/** How an action ended: it did what was asked, it is under way elsewhere (a payment waiting to settle), or it did not. */
export type Ending = "done" | "pending" | "failed";

/** The stages of one action, and when it began (ms); once it ended (`end`) they are frozen, and nothing more is told. */
export interface Trail {
  id: number;
  started: number;
  stages: { label: string; at: number }[];
  end?: { at: number; ending: Ending };
}

/** Which action is under way: a new one takes over from any other, unless it is `joining` the one that asked for it. */
export class Runs {
  private last = 0;
  active: number | null = null;
  /** How the action under way says it ended, if it has said; else it ended as its work did (returned: done, threw: failed). */
  settled: Ending | null = null;

  /** The action to run as: the one under way if `joining` one, else a new one (`fresh`). */
  start(joining: boolean): { id: number; fresh: boolean } {
    if (joining && this.active !== null) return { id: this.active, fresh: false };
    this.active = ++this.last;
    this.settled = null;
    return { id: this.active, fresh: true };
  }

  /** The action under way says how it ended, though its work goes on or returns as if it had not failed; none under way, nothing. */
  settle(ending: Ending): void {
    if (this.active !== null) this.settled = ending;
  }

  /** `id` ended: whether it was still the one under way (not taken over), which is then none. */
  end(id: number): boolean {
    if (this.active !== id) return false;
    this.active = null;
    this.settled = null;
    return true;
  }
}

export const begin = (id: number, now: number): Trail => ({ id, started: now, stages: [] });

/** `trail` told that stage `label` began for action `id`: unchanged if it is another action's, one that ended, or the stage already under way. */
export function tell(trail: Trail | null, id: number, label: string, now: number): Trail | null {
  if (trail === null || trail.id !== id || trail.end) return trail;
  const text = label.trim();
  if (!text || trail.stages[trail.stages.length - 1]?.label === text) return trail;
  return { ...trail, stages: [...trail.stages, { label: text, at: now }] };
}

/** `trail` with action `id` ended as `ending` at `now`, its stages and total frozen; unchanged if it is another's or already ended, none if it told no stage. */
export function finish(trail: Trail | null, id: number, ending: Ending, now: number): Trail | null {
  if (trail === null || trail.id !== id || trail.end) return trail;
  return trail.stages.length ? { ...trail, end: { at: now, ending } } : null;
}

/** Whole seconds, then minutes: "12 s", "1 min 5 s"; empty before a second has passed. */
export function elapsedWords(ms: number): string {
  const seconds = Math.floor(ms / 1000);
  if (seconds < 1) return "";
  return seconds < 60 ? `${seconds} s` : `${Math.floor(seconds / 60)} min ${seconds % 60} s`;
}

/** How long a finished stage took: tenths under 10 s ("0.4 s"), else as elapsed. */
export function tookWords(ms: number): string {
  return ms < 10_000 ? `${(Math.max(ms, 0) / 1000).toFixed(1)} s` : elapsedWords(ms);
}

export interface Recap {
  ending: Ending;
  /** "Done in 4.2 s", "Pending after 4.2 s", "Failed after 4.2 s". */
  total: string;
  /** Every stage with how long it took, the last up to the end. The final one is a check only if the action is done. */
  steps: { at: number; label: string; took: string; mark: Ending }[];
}

/** What a recap calls the time before the first stage the core told. */
export const GETTING_READY = "Getting ready";

/** Less time than that before the first stage is not a step of its own: it would read 0.0 s. */
const UNTOLD_MS = 100;

/** What to show of a `trail` that ended: null while it is under way. Every stage but the last was passed; the last stands for how it ended. The time before the first stage is a step of its own, so that the steps add up to the total. */
export function recap(trail: Trail): Recap | null {
  const { end } = trail;
  if (!end) return null;
  const first = trail.stages[0]?.at;
  const ready = first !== undefined && first - trail.started >= UNTOLD_MS ? [{ label: GETTING_READY, at: trail.started }] : [];
  const stages = [...ready, ...trail.stages];
  const last = stages.length - 1;
  const steps = stages.map((s, index) => {
    const next = stages[index + 1]?.at ?? end.at;
    return { at: s.at, label: s.label, took: tookWords(next - s.at), mark: index === last ? end.ending : ("done" as const) };
  });
  const total = tookWords(end.at - trail.started);
  return { ending: end.ending, total: end.ending === "done" ? `Done in ${total}` : end.ending === "pending" ? `Pending after ${total}` : `Failed after ${total}`, steps };
}

/** The stage under way while `trail` is: only the latest, none before the core tells one. */
export const current = (trail: Trail): string | null => trail.stages[trail.stages.length - 1]?.label ?? null;
