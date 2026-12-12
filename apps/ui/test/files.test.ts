import { describe, expect, test } from "bun:test";
import { fromBase64, readFile, readFiles, toBase64 } from "../src/files";
import { MOST_BYTES, MOST_FILES } from "../src/folder-read";

describe("base64 files", () => {
  test("round trips every byte", () => {
    const bytes = Uint8Array.from({ length: 256 }, (_, i) => i);
    expect([...fromBase64(toBase64(bytes))]).toEqual([...bytes]);
  });

  test("round trips more than one chunk", () => {
    const bytes = Uint8Array.from({ length: 100_000 }, (_, i) => (i * 7) % 256);
    expect(fromBase64(toBase64(bytes))).toEqual(bytes);
  });

  test("agrees with the host's standard alphabet", () => {
    expect(toBase64(new TextEncoder().encode("licash"))).toBe("bGljYXNo");
    expect(toBase64(new Uint8Array())).toBe("");
  });

  test("reads a file whole as a staged one", async () => {
    const file = new File([new Uint8Array([0, 1, 2])], "a.blob");
    expect(await readFile(file)).toEqual({ name: "a.blob", base64: "AAEC" });
  });

  test("refuses a file bigger than the host takes, before sending", async () => {
    const file = new File([new Uint8Array(10)], "big.blob");
    await expect(readFile(file, 5)).rejects.toMatchObject({ message: expect.stringContaining("too big") });
  });
});

const fake = (name: string, size: number, reads: string[]) =>
  ({ name, size, arrayBuffer: async () => (reads.push(name), new Uint8Array(1).buffer) }) as unknown as File;

describe("files chosen together", () => {
  test("exactly the most bytes in all are read, in order, one at a time", async () => {
    const reads: string[] = [];
    const read = await readFiles([fake("a", MOST_BYTES / 2, reads), fake("b", MOST_BYTES / 2, reads)], MOST_BYTES);
    expect(read.map((f) => f.name)).toEqual(["a", "b"]);
    expect(reads).toEqual(["a", "b"]);
  });

  test("one byte over the most in all reads nothing and returns nothing", async () => {
    const reads: string[] = [];
    await expect(readFiles([fake("a", MOST_BYTES / 2, reads), fake("b", MOST_BYTES / 2 + 1, reads)], MOST_BYTES)).rejects.toMatchObject({ message: expect.stringContaining("128 MB") });
    expect(reads).toEqual([]);
  });

  test("exactly the most files are read, one more reads nothing", async () => {
    const reads: string[] = [];
    const some = (n: number) => Array.from({ length: n }, (_, i) => fake(`f${i}`, 1, reads));
    expect(await readFiles(some(MOST_FILES), 10)).toHaveLength(MOST_FILES);
    reads.length = 0;
    await expect(readFiles(some(MOST_FILES + 1), 10)).rejects.toMatchObject({ message: expect.stringContaining("More than 4096") });
    expect(reads).toEqual([]);
  });

  test("a file over its own limit reads nothing, as before", async () => {
    const reads: string[] = [];
    await expect(readFiles([fake("a", 1, reads), fake("big", 11, reads)], 10)).rejects.toMatchObject({ message: expect.stringContaining("too big") });
    expect(reads).toEqual([]);
  });

  test("a file larger than it said stops the reading", async () => {
    const reads: string[] = [];
    const liar = { name: "liar", size: 1, arrayBuffer: async () => (reads.push("liar"), new ArrayBuffer(MOST_BYTES + 1)) } as unknown as File;
    await expect(readFiles([liar, fake("b", 1, reads)], MOST_BYTES + 2)).rejects.toMatchObject({ message: expect.stringContaining("128 MB") });
    expect(reads).toEqual(["liar"]);
  });
});
