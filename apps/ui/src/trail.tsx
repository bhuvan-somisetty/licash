// The stages an action went through, said as they happen: the one under way,
// the last few done, the time since it began. What the core reports, no more:
// an action it tells nothing of shows nothing here, and its button's own wait
// stays (style.css hides the button's seconds only beside a trail, which has
// them). The button's spinner is the only one; this is text and a dot.
// When the action ends the trail stays, frozen, with its total, until it is
// dismissed or the next action begins; nothing of it is kept beyond the screen.

import { useEffect, useMemo, useRef, useState } from "preact/hooks";
import type { Core } from "./core";
import { Icon } from "./icons";
import { type Ending, type Trail as TrailState, Runs, begin, elapsedWords, finish, recap, seen, tell } from "./trail-logic";

/**
 * The trail of the action under way (or, once it ended, frozen with its total
 * until `dismiss`ed or the next action), `act` to run one, `settle` for the
 * work to say how it ended when it does not throw, and `core`: the wallet's
 * with calls that tell their stages to the action under way when they are made.
 * A new action takes over from any other (stages and end of the old are then
 * dropped, so they never show in the new one), unless `joining`: it is part of
 * the action under way, which it asked for, and runs within it. An action ends
 * as done, or failed if its work threw, unless the work settled it otherwise.
 */
export function useTrail(wallet: Core) {
  const [trail, setTrail] = useState<TrailState | null>(null);
  const runs = useRef(new Runs()).current;
  const act = async <T,>(work: () => Promise<T>, joining = false): Promise<T> => {
    const { id, fresh } = runs.start(joining);
    if (fresh) setTrail(begin(id, performance.now()));
    let ending: Ending = "failed";
    try {
      const result = await work();
      ending = runs.settled ?? "done";
      return result;
    } finally {
      if (fresh && runs.end(id)) setTrail((t) => finish(t, id, ending, performance.now()));
    }
  };
  const settle = (ending: Ending) => runs.settle(ending);
  const dismiss = () => setTrail((t) => (t?.end ? null : t));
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
  return { trail, act: Object.assign(act, { settle, dismiss }), core };
}

/** An action that ended, frozen: its steps, each marked as done, pending or failed (the last stands for how it ended), and the total; every step with its time in advanced mode. */
function Recap(props: { trail: TrailState; advanced: boolean; dismiss: () => void }) {
  const shown = recap(props.trail, props.advanced);
  if (!shown) return null;
  return (
    <div class="trail" data-testid="trail" data-ending={shown.ending}>
      <ol class="trail-before" data-testid="trail-before">
        {shown.steps.map((s) => (
          <li key={`${s.at}:${s.label}`} data-mark={s.mark}>
            {s.mark === "done" ? <Icon name="check" size={14} /> : s.mark === "failed" ? <Icon name="close" size={14} /> : <span class="trail-dot rest" aria-hidden="true" />}
            <span class="trail-label">{s.label}</span>
            {s.took !== null ? <span class="trail-took">{s.took}</span> : null}
          </li>
        ))}
      </ol>
      <div class="trail-now">
        <span class="trail-live" role="status">
          <span class="trail-label trail-total" data-testid="trail-total">
            {shown.total}
          </span>
        </span>
        <button type="button" class="icon-button small trail-dismiss" onClick={props.dismiss} aria-label="Dismiss" data-testid="trail-dismiss">
          <Icon name="close" size={14} />
        </button>
      </div>
    </div>
  );
}

/** The stage under way with the ones before it, in advanced mode how long each took; nothing before the core tells a first. Once the action ended, what it went through and its total (`Recap`). */
export function Trail(props: { trail: TrailState; advanced: boolean; dismiss: () => void }) {
  const { trail, advanced } = props;
  const [now, setNow] = useState(performance.now());
  const ended = trail.end !== undefined;
  useEffect(() => {
    if (ended) return;
    const timer = setInterval(() => setNow(performance.now()), 1000);
    return () => clearInterval(timer);
  }, [trail.id, ended]);
  if (ended) return <Recap trail={trail} advanced={advanced} dismiss={props.dismiss} />;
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
