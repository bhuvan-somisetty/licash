// Backups at the hubs (Backup.kt `AutoBackupSheet`'s "Hub backups"): the
// wallet keeps a sealed copy of its notes at each hub that keeps them, on
// unless turned off, and reads it back to check. Here, the switch and where
// the backups stand at each hub; and the look for those of this wallet, which
// a wallet restored from its words makes first, and Settings again.

import { useEffect, useState } from "preact/hooks";
import { useAction } from "./action";
import { pokeAnswers, useAnswer, useCore, useHostState } from "./app";
import { failureOf } from "./core";
import { HUB_BACKUPS_SAYS, hubBackupLine, hubRestoreContractLines, hubRestoreSays } from "./backup-says";
import { lookForHubBackups } from "./hub-backups-logic";
import { Actions, Button, Line, Problem, Say, Sheet, Toggle, TopBar, Waited } from "./parts";
import type { Failure, HubBackupStatus, HubRestore, Network } from "./types";

/** A moment, in the person's own language and zone. */
const when = (seconds: number) => new Date(seconds * 1000).toLocaleString();

/** How the backups at the hubs stand, in a line for the Backup page. */
export const hubBackupsState = (on: boolean | null): string => (on === null ? "Sealed copy of your notes, at your hubs" : on ? "On, at your hubs" : "Off");

/** The backups at the hubs: the switch, each hub's standing, and the look for this wallet's backup again. */
export function HubBackupsSheet(props: { close: () => void }) {
  const core = useCore();
  const network = useHostState()?.network ?? null;
  const on = useAnswer<boolean>("hub_backups");
  const status = useAnswer<HubBackupStatus[]>("hub_backup_status");
  const [wanted, setWanted] = useState<boolean | null>(null);
  const [stage, setStage] = useState<string | null>(null);
  const [found, setFound] = useState<HubRestore | null>(null);
  const turning = useAction();
  const looking = useAction();
  const turn = async (to: boolean) => {
    setWanted(to);
    await turning.run(() => core.call("set_hub_backups", { on: to }));
    pokeAnswers();
    setWanted(null);
  };
  const look = async () => {
    setFound(null);
    const answer = await looking.run(() => lookForHubBackups(core, network, setStage));
    setStage(null);
    if (answer) setFound(answer);
    pokeAnswers();
  };
  const shown = wanted ?? on ?? true;
  return (
    <Sheet title="Hub backups" close={props.close} busy={stage !== null}>
      <Toggle title="Hub backups" sub={HUB_BACKUPS_SAYS} on={shown} disabled={on === null || wanted !== null} set={(to) => void turn(to)} testid="hub-backups" />
      {turning.failure ? <Problem title="Couldn't change it" failure={turning.failure} /> : null}
      {shown ? (
        (status ?? []).length ? (
          (status ?? []).map((s) => <Line key={s.hub} label={s.hub.replace(/^https?:\/\//, "")} value={hubBackupLine(s, when)} testid="hub-backup" />)
        ) : (
          <Say text="None of your hubs keeps backups yet." />
        )
      ) : null}
      {stage ? <Waited stage={stage} /> : null}
      {found ? <Say text={hubRestoreSays(found, when)} /> : null}
      {found ? hubRestoreContractLines(found).map((line) => <Say key={line} text={line} />) : null}
      {looking.failure ? <Problem title="Couldn't look for backups" failure={looking.failure} /> : null}
      <Button label="Look for hub backups again" kind="quiet" disabled={stage !== null} onClick={look} testid="hub-backups-look" />
    </Sheet>
  );
}

/**
 * The step after a wallet is restored from its words alone: the hubs asked
 * for the backup they keep of it, with what was found said, and skipped at any
 * time. `done` is told whether a hub of the wallet was found.
 */
export function FindHubBackups(props: { network: Network | null; done: (found: boolean) => void }) {
  const core = useCore();
  const [stage, setStage] = useState<string | null>(null);
  const [found, setFound] = useState<HubRestore | null>(null);
  const [failure, setFailure] = useState<Failure | null>(null);
  const run = async () => {
    setFound(null);
    setFailure(null);
    setStage("Finding hubs");
    try {
      setFound(await lookForHubBackups(core, props.network, setStage));
    } catch (e) {
      setFailure(failureOf(e));
    }
    setStage(null);
  };
  useEffect(() => {
    void run();
  }, []);
  return (
    <main class="page" data-testid="find-hub-backups">
      <TopBar title="Hub backups" />
      <Say text="Your hubs may keep a sealed copy of your notes, readable only with your 24 words. Looking for it brings back the notes and the hubs you had." />
      {stage ? <Waited stage={stage} /> : null}
      {found ? <Say text={hubRestoreSays(found, when)} /> : null}
      {found ? hubRestoreContractLines(found).map((line) => <Say key={line} text={line} />) : null}
      {failure ? <Problem title="Couldn't look for backups" failure={failure} /> : null}
      <Actions>
        {found && found.made_at !== null ? (
          <Button label="Continue" onClick={() => props.done(found.hubs > 0)} testid="find-hub-backups-done" />
        ) : (
          <Button label={stage ? "Skip" : "Continue"} onClick={() => props.done(false)} testid="find-hub-backups-skip" />
        )}
        {stage === null ? <Button label="Look for hub backups again" kind="quiet" onClick={run} testid="find-hub-backups-again" /> : null}
      </Actions>
    </main>
  );
}
