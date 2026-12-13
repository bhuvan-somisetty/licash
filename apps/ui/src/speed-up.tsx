// Speeding up a coin sent onchain that no block has taken, or a deposit's
// refund on its way: a sheet that asks what it costs, shows the fee now, the
// new fee and what arrives, and only on the person's word asks for it.

import { useEffect, useState } from "preact/hooks";
import { useAdvanced } from "./prefs";
import { useCore } from "./app";
import { failureOf } from "./core";
import { Actions, Button, Group, Line, Outcome, Problem, Say, Sheet, Waited } from "./parts";
import { explain } from "./send-logic";
import { SPEED_UP_FINAL, SPEED_UP_SAYS, SPEED_UP_TITLE, replacesLine, speedUpOutcome, speedUpRows } from "./speed-up-logic";
import type { Activity, CoinSent, SpeedUpQuote } from "./types";

/** `done` is called when the sheet is left after it worked: a sped up send is a line under a new id, so its details close. */
export function SpeedUpSheet(props: { activity: Activity; close: () => void; done: () => void }) {
  const core = useCore();
  const [advanced] = useAdvanced();
  const id = props.activity.id;
  const [quote, setQuote] = useState<SpeedUpQuote | null>(null);
  const [sent, setSent] = useState<CoinSent | null>(null);
  const [working, setWorking] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);

  useEffect(() => {
    let current = true;
    core.call<SpeedUpQuote>("speed_up_quote", { id }).then(
      (q) => current && setQuote(q),
      (e) => current && setFailure(explain(failureOf(e))),
    );
    return () => {
      current = false;
    };
  }, [core, id]);

  const speedUp = async () => {
    if (!quote) return;
    setFailure(null);
    setWorking(true);
    try {
      setSent(await core.call<CoinSent>("speed_up", { id, fee_rate: quote.fee_rate }));
    } catch (e) {
      setFailure(explain(failureOf(e)));
    } finally {
      setWorking(false);
    }
  };

  if (sent) {
    const outcome = speedUpOutcome(sent);
    const finish = replacesLine(props.activity) ? props.done : props.close;
    return (
      <Sheet title={SPEED_UP_TITLE} close={finish}>
        <div data-testid="speed-up-outcome">
          <Outcome mark={outcome.mark} title={outcome.title} line={outcome.line} cheer>
            <Button label="Done" onClick={finish} testid="speed-up-done" />
          </Outcome>
        </div>
      </Sheet>
    );
  }

  return (
    <Sheet title={SPEED_UP_TITLE} close={props.close} busy={working}>
      <div data-testid="speed-up">
        <Say text={SPEED_UP_SAYS} />
        {quote ? (
          <>
            <Group>
              {speedUpRows(quote, advanced).map((r) => (
                <Line key={r.tag} label={r.label} value={r.value} testid={r.tag} />
              ))}
            </Group>
            <Say text={SPEED_UP_FINAL} />
          </>
        ) : failure ? null : (
          <Waited />
        )}
        {failure ? <Problem title="Couldn't speed it up" failure={failure} /> : null}
        <Actions>{quote ? <Button label="Speed up" onClick={speedUp} disabled={working} testid="speed-up-confirm" /> : null}</Actions>
      </div>
    </Sheet>
  );
}
