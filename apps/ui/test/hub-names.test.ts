import { describe, expect, test } from "bun:test";
import { addRecommended } from "../src/first-hub-logic";
import { called, readHubName, shownName, writeHubName, type Store } from "../src/prefs";

const ANDROID = `${import.meta.dir}/../../mobile/android/app/src/main/kotlin/org/licash/wallet`;

const memory = (): Store & { data: Record<string, string> } => {
  const data: Record<string, string> = {};
  return { data, getItem: (k) => data[k] ?? null, setItem: (k, v) => void (data[k] = v) };
};

describe("a hub called by the name it announced (Money.kt called)", () => {
  test("is its address until a name is kept: nothing stored proves nothing", () => {
    const store = memory();
    expect(readHubName(store, "https://hub.example:8080")).toBeNull();
    expect(called("https://hub.example:8080", store)).toBe("hub.example:8080");
    expect(called("https://hub.example:8080", null)).toBe("hub.example:8080");
  });

  test("is the kept name, whatever the trailing slash", () => {
    const store = memory();
    writeHubName(store, "https://hub.example/", "  Fast   Hub ");
    expect(called("https://hub.example", store)).toBe("Fast Hub");
    expect(called("https://hub.example/", store)).toBe("Fast Hub");
    expect(called("https://other.example", store)).toBe("other.example");
  });

  test("keeps no blank or missing name", () => {
    const store = memory();
    writeHubName(store, "https://hub.example", "   ");
    writeHubName(store, "https://hub.example", null);
    writeHubName(store, "https://hub.example", undefined);
    expect(store.data).toEqual({});
  });

  test("survives a storage that throws", () => {
    const broken: Store = {
      getItem: () => {
        throw new Error("denied");
      },
      setItem: () => {
        throw new Error("denied");
      },
    };
    expect(called("https://hub.example", broken)).toBe("hub.example");
    expect(() => writeHubName(broken, "https://hub.example", "Name")).not.toThrow();
  });

  test("a recommended hub is kept under its name once added, not when it fails", async () => {
    const store = memory();
    const page = globalThis as { localStorage?: Store };
    const before = page.localStorage;
    page.localStorage = store;
    try {
      const call = async (_m: string, a: unknown) => {
        if ((a as { url: string }).url === "https://down.example") throw new Error("down");
      };
      await addRecommended({ call } as never, [
        { name: "Nice", url: "https://nice.example" },
        { name: "Down", url: "https://down.example" },
      ]);
      expect(called("https://nice.example", store)).toBe("Nice");
      expect(called("https://down.example", store)).toBe("down.example");
    } finally {
      page.localStorage = before;
    }
  });
});

describe("the name as shown (Hubs.kt shownName)", () => {
  test("words one space apart, at most 40 characters, no control or formatting ones", () => {
    expect(shownName("a \t b\nc")).toBe("a b c");
    expect(shownName("a\u0007b\u202ec")).toBe("abc");
    expect(shownName("x".repeat(60))).toBe("x".repeat(40));
    expect(shownName(`${"x".repeat(39)} y`)).toBe("x".repeat(39));
    expect(shownName(" \n ")).toBeNull();
  });

  test("is Android's rule", async () => {
    const kotlin = await Bun.file(`${ANDROID}/ui/Hubs.kt`).text();
    expect(kotlin).toContain("fun shownName(announced: String): String?");
    expect(kotlin).toContain(".take(40)");
    expect(kotlin).toContain("engine.addHub(f.hub.url, f.name)");
  });

  test("is named and kept as Android does: `hubName ?: name`, written when added, not cleared on removal", async () => {
    expect(await Bun.file(`${ANDROID}/ui/Money.kt`).text()).toContain("fun Engine.called(url: String): String = hubName(url) ?: name(url)");
    const engine = await Bun.file(`${ANDROID}/Engine.kt`).text();
    expect(engine).toContain("announced?.let(::shownName)?.let { prefs.nameHub(hub.url, it) }");
    const removal = engine.slice(engine.indexOf("suspend fun removeHub"), engine.indexOf("fun hubName"));
    expect(removal).not.toContain("nameHub");
  });
});
