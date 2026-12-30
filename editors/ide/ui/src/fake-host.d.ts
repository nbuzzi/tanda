import type { Change, ErrorCode, Folder, Host, Permission, Problem, Settings, Tested } from "./host";

/** What a program of the fake does, instead of running. */
export interface Script {
  /** Beyond what the folder allows: they are asked for */
  needs?: Permission[];
  printed?: string[];
  value?: string;
  /** New texts by path. null deletes the file. */
  writes?: Record<string, string | null>;
  /** It fails with these and changes nothing. */
  problems?: Problem[];
  ran?: string[];
  tests?: Tested[];
  /** How long it takes, so that it can be cancelled */
  milliseconds?: number;
}

export interface FakeOptions {
  /** What `language.check` finds in a file of this path, while its text has `if` in it */
  checks?: Record<string, (Problem & { if: string })[]>;
  /** Texts by path; bytes are a file that is not text. Folders come from the paths. */
  files?: Record<string, string | Uint8Array>;
  /** Links by path: a path in the folder, or null for a place outside of it */
  links?: Record<string, string | null>;
  /** null: no folder is open */
  folder?: string | null;
  trusted?: boolean;
  /** By path of the program */
  programs?: Record<string, Script>;
  settings?: Partial<Settings>;
  /** Calls that this engine does not have */
  missing?: string[];
  /** Each answer waits so long. Default 0 */
  delay?: number;
  /** Answers messages to the language server. Without it: nothing is found, and nothing is wrong. */
  language?: (message: any, send: (message: any) => void) => void;
}

export interface Control {
  /** All calls so far */
  calls: { method: string; input: any }[];
  text(path: string): string | undefined;
  /** As another program would do it */
  change(path: string, text: string | null): void;
  /** The next call of this name ends with the error. */
  fail(method: string, code: ErrorCode, data?: any): void;
  tell: (name: string, data: any) => void;
  languageDies(): void;
  /** The whole engine is gone. */
  end(): void;
  /** What the dialog for folders answers next */
  chosen: Folder | null;
  /** Terminals, programs and language servers that still run: 0 after a screen closed well */
  running(): number;
}

export function fakeHost(options?: FakeOptions): { host: Host; control: Control };
export type { Change };
