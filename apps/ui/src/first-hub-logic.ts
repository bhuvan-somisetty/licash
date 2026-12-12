import { configured, type Known, type Recommended } from "./recommended-hubs";
import { failureOf, type Core } from "./core";
import { pageStore, writeHubName } from "./prefs";
import { explain } from "./send-logic";
import type { Network } from "./types";

export const recommendedHubs = (network: Network | null, config: Recommended = configured()): Known[] => (network ? (config[network] ?? []) : []);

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
