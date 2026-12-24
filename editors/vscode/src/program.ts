// Finds the program tanda, asks what it can do, and writes its command line. Nothing here knows the editor.
import { execFile } from "node:child_process";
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
    // Windows copies a path with quotes around it.
    const full = setting.replace(/^"(.*)"$/, "$1").replace(/^~(?=[\\/])/, homedir());
    return isAbsolute(full) && runs(full) ? full : undefined;
  }
  // The last one is where `cargo install` puts it. An editor that was not started from a terminal often does not know that folder.
  const folders = [...path.split(delimiter).map((f) => f.replace(/^"(.*)"$/, "$1")), join(homedir(), ".cargo", "bin")];
  return folders.filter((f) => isAbsolute(f)).map((f) => join(f, file)).find(runs);
}

/** `old` is a Tanda without what this extension uses. `broken` does not run, or is another program with this name. */
export type State = { is: "good"; version: string } | { is: "old"; version: string } | { is: "broken"; why: string };

/** What the extension uses, as it stands in the help of the program */
const NEEDED = ["tanda lsp", "tanda fmt", "--only", "--file-names"];

export async function examine(file: string): Promise<State> {
  const ask = (option: string) =>
    new Promise<string>((done, failed) => {
      // In the home folder, because a program must not find anything of the open folder.
      const options = { cwd: homedir(), timeout: 15_000, windowsHide: true };
      execFile(file, [option], options, (error, out) => (error ? failed(error) : done(out)));
    });
  try {
    const [first, help] = [await ask("--version"), await ask("--help")];
    const version = /^tanda (\S+)\s*$/.exec(first)?.[1];
    if (!version) return { is: "broken", why: first.trim().split("\n")[0].slice(0, 200) };
    return { is: NEEDED.every((word) => help.includes(word)) ? "good" : "old", version };
  } catch (e) {
    return { is: "broken", why: (e instanceof Error ? e.message : String(e)).trim().split("\n")[0].slice(0, 200) };
  }
}

/** Exactly what the settings say. A value that would be read as something else is refused, and not repaired. */
export function flags(p: Permissions): string[] {
  const out: string[] = [];
  for (const kind of ["exec", "net", "env"] as const) {
    const names = p[kind];
    const wrong = names.find((n) => typeof n !== "string" || !n.trim() || n.includes(","));
    if (wrong !== undefined) throw new Error(`tanda.permissions.${kind}: ${JSON.stringify(wrong)}`);
    if (names.includes("*")) out.push(`--allow-${kind}`);
    else if (names.length) out.push(`--allow-${kind}=${names.join(",")}`);
  }
  for (const kind of ["read", "write"] as const) {
    for (const folder of p[kind]) {
      if (typeof folder !== "string" || !folder.trim()) throw new Error(`tanda.permissions.${kind}: ""`);
      out.push(`--allow-${kind}=${folder}`);
    }
  }
  if (p.readOnly) out.push("--read-only");
  return out;
}

/** One test in the answer of `tanda test --json` */
export interface Tested {
  name: string;
  ok: boolean;
  error?: Problem;
  printed?: string[];
}

export interface Problem {
  code: string;
  line: number | null;
  column: number | null;
  msg: string;
}

/** What `tanda test --json` answered: the tests, or why none of them ran. */
export function answer(out: string): { tests?: Tested[]; errors?: Problem[] } | undefined {
  try {
    const json = JSON.parse(out);
    return Array.isArray(json.tests) || Array.isArray(json.errors) ? json : undefined;
  } catch {
    return undefined;
  }
}
