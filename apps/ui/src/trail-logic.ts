// What a long action tells while it goes on: the stages the core reports, in
// order, each with when it began. Only what was reported is kept; nothing is
// guessed. An action is told apart by its `id`, so that a stage reported late
// by an earlier action is not taken for the present one's.

/** The stages of one action, and when it began (ms). */
export interface Trail {
  id: number;
  started: number;
  stages: { label: string; at: number }[];
}

/** Which action is under way: a new one takes over from any other, unless it is `joining` the one that asked for it. */
export class Runs {
  private last = 0;
  active: number | null = null;

  /** The action to run as: the one under way if `joining` one, else a new one (`fresh`). */
  start(joining: boolean): { id: number; fresh: boolean } {
    if (joining && this.active !== null) return { id: this.active, fresh: false };
    this.active = ++this.last;
    return { id: this.active, fresh: true };
  }

  /** `id` ended: whether it was still the one under way (not taken over), which is then none. */
  end(id: number): boolean {
    if (this.active !== id) return false;
    this.active = null;
    return true;
  }
}

/** How many finished stages stay in view beside the one under way. */
export const RECENT = 2;

export const begin = (id: number, now: number): Trail => ({ id, started: now, stages: [] });

/** `trail` told that stage `label` began for action `id`: unchanged if it is another action's, or the stage already under way. */
export function tell(trail: Trail | null, id: number, label: string, now: number): Trail | null {
  if (trail === null || trail.id !== id) return trail;
  const text = label.trim();
  if (!text || trail.stages[trail.stages.length - 1]?.label === text) return trail;
  return { ...trail, stages: [...trail.stages, { label: text, at: now }] };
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

export interface Seen {
  /** The stage under way, null before one is reported. */
  now: string | null;
  /** The last few stages finished, oldest first, each with how long it took. */
  before: { at: number; label: string; took: string }[];
}

/** What of `trail` to show: the stage under way, and the `RECENT` before it. */
export function seen(trail: Trail): Seen {
  const { stages } = trail;
  const last = stages.length - 1;
  const before = stages.slice(Math.max(0, last - RECENT), Math.max(last, 0)).map((s, i, shown) => {
    const next = shown[i + 1] ?? stages[last]!;
    return { at: s.at, label: s.label, took: tookWords(next.at - s.at) };
  });
  return { now: stages[last]?.label ?? null, before };
}
