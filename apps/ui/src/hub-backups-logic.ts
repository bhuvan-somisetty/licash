// Looking for the backups at the hubs (`restore_from_hubs`): which hubs to
// ask, and the answer, for the restore from words and for Settings' "Look
// for hub backups again".

import { candidateHubs } from "./backup-says";
import type { Core } from "./core";
import { recommendedHubs } from "./first-hub-logic";
import type { Hub, HubRestore, HubsFound, Network } from "./types";

/** What a look at no hub found. */
export const NO_HUBS_TO_ASK: HubRestore = { made_at: null, from: null, hubs: 0, notes: 0, balance_msat: 0, unreachable: [], problems: [], contracts: 0, recoveries: 0, contract_problems: [] };

/**
 * Ask the hubs the wallet trusts, those the build recommends for `network` and
 * those announced for the backup of this wallet, and merge the newest one
 * found into it. `stage` is told what is being done. Looking again only adds.
 */
export async function lookForHubBackups(core: Pick<Core, "call">, network: Network | null, stage: (label: string) => void): Promise<HubRestore> {
  stage("Finding hubs");
  const known = await core.call<Hub[]>("hubs").catch(() => [] as Hub[]);
  const announced = await core.call<HubsFound>("find_hubs", { relays: [] }).catch(() => null);
  const urls = candidateHubs(
    known.map((hub) => hub.url),
    recommendedHubs(network).map((hub) => hub.url),
    (announced?.hubs ?? []).map((found) => found.hub.url),
  );
  if (!urls.length) return NO_HUBS_TO_ASK;
  stage(`Looking for a backup at ${urls.length} ${urls.length === 1 ? "hub" : "hubs"}`);
  return core.call<HubRestore>("restore_from_hubs", { urls });
}
