// Finds the program tanda and writes its command line. Nothing here knows the editor.
import { accessSync, constants, statSync } from "node:fs";
import { homedir } from "node:os";
import { delimiter, isAbsolute, join } from "node:path";

export interface Permissions {
  exec: string[];
  net: string[];
  env: string[];
  read: string[];
  write: string[];
  readOnly: boolean;
}

function runs(file: string): boolean {
  try {
    accessSync(file, constants.X_OK);
    return statSync(file).isFile();
  } catch {
    return false;
  }
}

/** The full path of the program. Never only its name: Windows would then look in the open folder first. */
export function find(setting: string, path = process.env.PATH ?? "", windows = process.platform === "win32"): string | undefined {
  const file = windows ? "tanda.exe" : "tanda";
  if (setting) {
    const full = setting.replace(/^~(?=[\\/])/, homedir());
    return isAbsolute(full) && runs(full) ? full : undefined;
  }
  // The last one is where `cargo install` puts it. An editor that was not started from a terminal often does not know that folder.
  const folders = [...path.split(delimiter), join(homedir(), ".cargo", "bin")];
  return folders.filter((f) => isAbsolute(f)).map((f) => join(f, file)).find(runs);
}

/** Exactly what the settings say. A value that would be read as something else is refused, and not repaired. */
export function flags(p: Permissions): string[] {
  const out: string[] = [];
  for (const kind of ["exec", "net", "env"] as const) {
    const names = p[kind];
    const wrong = names.find((n) => typeof n !== "string" || !n.trim() || n.includes(","));
    if (wrong !== undefined) throw new Error(`tanda.permissions.${kind} has the value ${JSON.stringify(wrong)}, which is not one name`);
    if (names.includes("*")) out.push(`--allow-${kind}`);
    else if (names.length) out.push(`--allow-${kind}=${names.join(",")}`);
  }
  for (const kind of ["read", "write"] as const) {
    for (const folder of p[kind]) {
      if (typeof folder !== "string" || !folder.trim()) throw new Error(`tanda.permissions.${kind} has an empty folder`);
      out.push(`--allow-${kind}=${folder}`);
    }
  }
  if (p.readOnly) out.push("--read-only");
  return out;
}

export interface Speed {
  native: boolean;
  workers: number;
}

/** `--native` and `--workers`, only for the commands that take them. 0 workers: the option is left out. */
export function speed(how: "run" | "watch" | "test" | "plan", { native, workers }: Speed): string[] {
  if (workers !== 0 && !(Number.isInteger(workers) && workers >= 1 && workers <= 64)) throw new Error("tanda.workers is a whole number from 1 to 64, or 0");
  const out = native && how !== "plan" ? ["--native"] : [];
  if (workers && how === "run") out.push(`--workers=${workers}`);
  return out;
}
