// Restoring from the automatic backup's folder (Backup.kt `Find backup`): the
// person picks the folder a sync tool carries the backups in, and the files
// of the wallet's own folder, `Licash-<id>`, in it or the one picked, are read
// whole, as if chosen one by one. In a browser with the File System Access
// API (Chromium's); in the desktop app, the system's dialog names the folder
// (`choose_folder`) and the host reads it (`read_backup_folder`: only backup
// files, no links, a size cap), as the view cannot.

import { toBase64 } from "./bytes";
import type { Core } from "./core";
import type { Staged } from "./types";
import { supportsFolder } from "./web-folder";

/** The most files read (Folder.kt `MOST_BACKUP_FILES`): a folder with more is not one of backups. */
export const MOST_FILES = 4096;

/** The most bytes of files read in all (the host's `READ_BYTES_MOST`): more is not a set of backups. */
export const MOST_BYTES = 128 * 1024 * 1024;

/** A folder or file as far as reading backups needs. */
export interface Entry {
  kind: "file" | "directory";
  name: string;
  getFile?(): Promise<{ size: number; arrayBuffer(): Promise<ArrayBuffer> }>;
  values?(): AsyncIterable<Entry>;
}

/** Whether `name` is a file of a backup: a snapshot or a state kept beside it. */
export const isBackupFile = (name: string): boolean => /^[sb]-[0-9a-zA-Z_-]+\.lcb$/.test(name);

/** Whether `name` is a wallet's backup folder. */
export const isBackupFolder = (name: string): boolean => /^Licash-[0-9a-f]+$/.test(name);

/**
 * Files read whole as base64, one after the other so that only one is held
 * as bytes at a time. Their sizes are summed first: more than `MOST_BYTES` in
 * all fails before any is read, and a file that turns out larger than it said
 * stops the reading, so nothing is returned of a partial read.
 */
export async function readWithinBudget(files: { name: string; size: number; arrayBuffer(): Promise<ArrayBuffer> }[]): Promise<Staged[]> {
  const tooMany = { kind: "failed", message: `The files are more than ${MOST_BYTES / (1024 * 1024)} MB in all: choose fewer.` };
  if (files.reduce((sum, f) => sum + f.size, 0) > MOST_BYTES) throw tooMany;
  const out: Staged[] = [];
  let read = 0;
  for (const file of files) {
    const bytes = new Uint8Array(await file.arrayBuffer());
    read += bytes.length;
    if (read > MOST_BYTES) throw tooMany;
    out.push({ name: file.name, base64: toBase64(bytes) });
  }
  return out;
}

/**
 * The backup files in `root` and in its folders named as a backup's, each at
 * most `most` bytes (a larger one is not a backup's, as the host would refuse
 * it) read whole as base64. Fails if the folder holds more than `MOST_FILES`
 * entries or the files are more than `MOST_BYTES` in all.
 */
export async function readBackupFolder(root: Entry, most: number): Promise<Staged[]> {
  const found: { name: string; size: number; arrayBuffer(): Promise<ArrayBuffer> }[] = [];
  let seen = 0;
  const visit = async (dir: Entry, folders: boolean): Promise<void> => {
    for await (const entry of dir.values?.() ?? []) {
      if (++seen > MOST_FILES) throw { kind: "failed", message: `The folder holds more than ${MOST_FILES} files: choose the one the backups are in.` };
      if (entry.kind === "directory") {
        if (folders && isBackupFolder(entry.name)) await visit(entry, false);
      } else if (isBackupFile(entry.name) && entry.getFile) {
        const file = await entry.getFile();
        if (file.size > most) continue;
        found.push({ name: entry.name, size: file.size, arrayBuffer: () => file.arrayBuffer() });
      }
    }
  };
  // A wallet's own folder, chosen itself, holds no other.
  await visit(root, !isBackupFolder(root.name));
  return readWithinBudget(found);
}

interface Tauri {
  core: { invoke(command: string, args?: Record<string, unknown>): Promise<unknown> };
}

const tauri = () => (globalThis as { __TAURI__?: Tauri }).__TAURI__;

/** Whether the person can choose a folder of backups to restore from here. */
export const canReadFolder = (core: Core): boolean => (core.kind === "desktop" ? tauri() !== undefined : supportsFolder());

/** The backup files of a folder the person chooses, read; null if none was chosen. `most` is the largest a file may be. */
export async function chooseBackupFolder(core: Core, most: number): Promise<Staged[] | null> {
  if (core.kind === "desktop") {
    const path = await tauri()?.core.invoke("choose_folder");
    return typeof path === "string" && path ? core.call<Staged[]>("read_backup_folder", { path }) : null;
  }
  const folder = await pickBackupFolder();
  return folder ? readBackupFolder(folder, most) : null;
}

/** The folder the person picks to read from; null if none. */
export async function pickBackupFolder(): Promise<Entry | null> {
  try {
    const picker = (globalThis as unknown as { showDirectoryPicker(options: { mode: "read" }): Promise<Entry> }).showDirectoryPicker;
    return await picker.call(globalThis, { mode: "read" });
  } catch (e) {
    if ((e as { name?: string }).name === "AbortError") return null;
    throw { kind: "failed", message: `The folder could not be opened: ${(e as Error).message}` };
  }
}
