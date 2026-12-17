import { configured, type Known, type Recommended } from "./recommended-hubs";
import { failureOf, type Core } from "./core";
import { pageStore, writeHubName } from "./prefs";
import { explain } from "./send-logic";
import type { Network } from "./types";

export const recommendedHubs = (network: Network | null, config: Recommended = configured()): Known[] => (network ? (config[network] ?? []) : []);

/** Said where no hub was found for a wallet without one, naming its network as Android's (Hubs.kt `noHubsOn`): mainnet as "mainnet". */
export const noHubsOn = (network: Network | null): string =>
  network ? `No hubs found on ${network === "bitcoin" ? "mainnet" : network[0]!.toUpperCase() + network.slice(1)}` : "No hubs found";

/** Whether a hub has room for a new vault, as it says (the core's `contract_room`). */
export type Room = "open" | "full" | "unfunded";

export async function addRecommended(core: Pick<Core, "call">, hubs: Known[]): Promise<string[]> {
  const problems: string[] = [];
  const seen = new Set<string>();
  for (const { name, url } of hubs) {
    const key = url.replace(/\/+$/, "");
    if (seen.has(key)) continue;
    seen.add(key);
    try {
      await core.call("add_hub", { url });
      writeHubName(pageStore(), url, name);
    } catch (e) {
      problems.push(`${name}: ${explain(failureOf(e))}`);
    }
  }
  return problems;
}
