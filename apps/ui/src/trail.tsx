// The stages an action went through, said as they happen: the one under way,
// the last few done, the time since it began. What the core reports, no more:
// an action it tells nothing of shows nothing here, and its button's own wait
// stays (style.css hides the button's seconds only beside a trail, which has
// them). The button's spinner is the only one; this is text and a dot.

import { useEffect, useMemo, useRef, useState } from "preact/hooks";
import type { Core } from "./core";
import { Icon } from "./icons";
import { type Trail as TrailState, Runs, begin, elapsedWords, seen, tell } from "./trail-logic";

/**
 * The trail of the action under way, `act` to run one, and `core`: the wallet's
 * with calls that tell their stages to the action under way when they are made.
 * A new action takes over from any other (stages and end of the old are then
 * dropped, so they never show in the new one), unless `joining`: it is part of
 * the action under way, which it asked for, and runs within it.
 */
export function useTrail(wallet: Core) {
  const [trail, setTrail] = useState<TrailState | null>(null);
  const runs = useRef(new Runs()).current;
  const act = async <T,>(work: () => Promise<T>, joining = false): Promise<T> => {
    const { id, fresh } = runs.start(joining);
    if (fresh) setTrail(begin(id, performance.now()));
    try {
      return await work();
    } finally {
      if (fresh && runs.end(id)) setTrail(null);
    }
  };
  const core = useMemo(
    () =>
      Object.create(wallet, {
        call: {
          value: <T,>(method: string, args?: Record<string, unknown>): Promise<T> => {
            const id = runs.active;
            return wallet.call<T>(method, args, id === null ? undefined : (label) => setTrail((t) => tell(t, id, label, performance.now())));
          },
        },
      }) as Core,
    [wallet],
  );
  return { trail, act, core };
}

/** The stage under way with the ones before it, in advanced mode how long each took; nothing before the core tells a first. */
export function Trail(props: { trail: TrailState; advanced: boolean }) {
  const { trail, advanced } = props;
  const [now, setNow] = useState(performance.now());
  useEffect(() => {
    const timer = setInterval(() => setNow(performance.now()), 1000);
    return () => clearInterval(timer);
  }, [trail.id]);
  const shown = seen(trail);
  if (shown.now === null) return null;
  return (
    <div class="trail" data-testid="trail">
      {shown.before.length ? (
        <ol class="trail-before" data-testid="trail-before">
          {shown.before.map((s) => (
            <li key={`${s.at}:${s.label}`}>
              <Icon name="check" size={14} />
              <span class="trail-label">{s.label}</span>
              {advanced ? <span class="trail-took">{s.took}</span> : null}
            </li>
          ))}
        </ol>
      ) : null}
      <div class="trail-now">
        <span class="trail-dot" aria-hidden="true" />
        <span class="trail-live" role="status">
          <span class="trail-label" key={trail.stages.length} data-testid="trail-now">
            {shown.now}
          </span>
        </span>
        <span class="trail-elapsed" aria-hidden="true" data-testid="trail-elapsed">
          {elapsedWords(now - trail.started)}
        </span>
      </div>
    </div>
  );
}
