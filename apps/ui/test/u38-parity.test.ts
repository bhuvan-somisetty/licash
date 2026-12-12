// U38: a hub's page and the cold storage form say the same as Android (Hubs.kt HubFees, Cold.kt).

import { describe, expect, test } from "bun:test";
import { span } from "../src/format";

const ANDROID = "../mobile/android/app/src/main/kotlin/org/licash/wallet/ui";

describe("a hub's timing is a technical detail, in advanced mode only (Hubs.kt answeringRows)", () => {
  test("the page shows Paused for and Answers in under Answering, only when advanced", async () => {
    const page = await Bun.file("src/settings-hubs.tsx").text();
    const kotlin = await Bun.file(`${ANDROID}/Hubs.kt`).text();
    const group = page.slice(page.indexOf('<Group title="Answering">'));
    expect(page).toContain('{advanced && (typeof resting === "number" || typeof answers === "number") ? (');
    expect(group).toContain('label="Paused for"');
    expect(group).toContain('label="Answers in"');
    expect(page.slice(0, page.indexOf('<Group title="Answering">'))).not.toContain('label="Paused for"');
    expect(kotlin).toContain('Group("Answering")');
    expect(kotlin).toContain('WayRow("Paused for"');
    expect(kotlin).toContain('WayRow("Answers in"');
  });
  test("a span of milliseconds reads as Android's msSpan does", () => {
    expect([850, 45_000, 90_000, 3_600_000, 7_200_000, 172_800_000].map(span)).toEqual(["1 s", "45 s", "2 min", "1 hour", "2 hours", "2 days"]);
  });
});

describe("the cold storage threshold is one label on both (Cold.kt)", () => {
  test("Withdraw above, shown and asked, never Withdraw past", async () => {
    const page = await Bun.file("src/settings-apps.tsx").text();
    const kotlin = await Bun.file(`${ANDROID}/Cold.kt`).text();
    for (const text of [page, kotlin]) {
      expect(text).toContain('Withdraw above"');
      expect(text).toContain("Withdraw above (sat)");
      expect(text).toContain("Based on your available Licash balance");
      expect(text).not.toContain("Withdraw past");
    }
  });
});
