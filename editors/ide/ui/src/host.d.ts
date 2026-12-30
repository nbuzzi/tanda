/**
 * What the screen of the IDE may ask of the computer. This is the only way out of the screen. The rules behind it are in docs/ide-host.md, and
 * the names and limits in crates/ide/protocol.json. A test keeps the three together.
 *
 * All calls: one object in, a promise out. It ends with a result or with a HostError, exactly once. `signal` cancels it.
 */

/** Relative to the open folder, with `/`, without `.` and `..`. "" is the folder itself. */
export type Path = string;
/** Names the content of a file. Compare it only for being the same. */
export type Version = string;
/** Chosen by the screen, at most 64 characters. The events of the call bring it back. */
export type Tag = string;
export type Language = "en" | "es";

export type ErrorCode =
  | "E_INPUT" // the input has a wrong form
  | "E_METHOD" // no such call
  | "E_NOT_BUILT" // this version of the engine does not have it: see host.about.methods
  | "E_PROTOCOL" // no common version
  | "E_TOO_LARGE" // over a limit; data: { limit, most }
  | "E_CANCELLED" // the screen, or the end of the engine, stopped it; data of a program: { ran }
  | "E_BUSY" // one program at a time in a folder, or too many calls
  | "E_NO_FOLDER"
  | "E_TRUST" // the folder is not trusted: show the question of trust.ask
  | "E_DENIED" // the user said no to the permissions
  | "E_TOKEN" // no open question has this token
  | "E_PATH" // the text cannot be a path
  | "E_OUTSIDE" // it leads out of the folder, for example through a link
  | "E_NOT_FOUND"
  | "E_EXISTS"
  | "E_CHANGED" // the content is not the version that was named; data: { version }, null when the file is gone
  | "E_NOT_TEXT"
  | "E_IO" // what the system said is in message
  | "E_ENDED" // the engine is gone; every open call gets it
  | "E_INTERNAL";

/** What a call rejects with. `message` is English, for a log. For people: `texts["error." + code]`. */
export interface HostError extends Error {
  code: ErrorCode;
  data?: any;
}

export interface CallOptions {
  /** After it the call still ends: with E_CANCELLED, or with its result when it was already done. */
  signal?: AbortSignal;
}
type Call<In, Out> = (input: In, options?: CallOptions) => Promise<Out>;
type Nothing = Record<string, never>;

// ---- The folder

export interface Folder {
  id: string;
  /** Last part of its path */
  name: string;
  /** Only to show it. No call takes it. */
  place: string;
  trusted: boolean;
}

export interface FolderCalls {
  /** Shows the dialog of the system. It belongs to the window: a page never sends the path of a folder. null: the person closed the dialog. */
  choose: Call<Nothing, { folder: Folder | null }>;
  current: Call<Nothing, { folder: Folder | null }>;
  /** Newest first, at most 20, only those that are still there. */
  recent: Call<Nothing, { folders: Folder[] }>;
  /** One of `recent`. Errors: E_NOT_FOUND. */
  reopen: Call<{ id: string }, { folder: Folder }>;
  /** Stops all that runs there. */
  close: Call<Nothing, Nothing>;
}

// ---- Files

export interface Entry {
  name: string;
  path: Path;
  kind: "file" | "folder" | "link" | "other";
  /** Of a link: what is at its end. The screen opens only "file" and "folder". */
  to?: "file" | "folder" | "outside" | "nothing";
  /** Bytes, of a file */
  size?: number;
  /** Git ignores it, or its name begins with a dot. */
  quiet: boolean;
}

export interface TextFile {
  path: Path;
  /** Exactly as on the disk, with its ends of lines, without the mark at the beginning. */
  text: string;
  /** It begins with a byte order mark. */
  mark: boolean;
  version: Version;
  writable: boolean;
}

export interface FileCalls {
  /** One folder, not what is below. Folders first, then by name. `more`: there were over 10,000. Errors: E_NOT_FOUND, E_OUTSIDE. */
  list: Call<{ path: Path }, { entries: Entry[]; more: boolean }>;
  /** Errors: E_NOT_FOUND, E_NOT_TEXT, E_TOO_LARGE, E_OUTSIDE. */
  read: Call<{ path: Path }, TextFile>;
  /**
   * Whole file or nothing. `version` is what the text was made from, null for a file that must not be there yet.
   * Errors: E_CHANGED, E_EXISTS, E_TOO_LARGE, E_OUTSIDE.
   */
  write: Call<{ path: Path; text: string; mark?: boolean; version: Version | null }, { version: Version }>;
  /** With the folders above it. Errors: E_EXISTS. */
  create: Call<{ path: Path; kind: "file" | "folder" }, Nothing>;
  /** Never on top of something. Errors: E_NOT_FOUND, E_EXISTS. */
  rename: Call<{ from: Path; to: Path }, Nothing>;
  /**
   * A copy is kept outside of the folder until it is closed, and `restore` brings it back. Over 200 MB: E_TOO_LARGE; then ask the person and
   * send `forever: true`, which keeps nothing and answers null. A link goes away, and not what is at its end.
   */
  remove: Call<{ path: Path; forever?: boolean }, { restore: string | null }>;
  /** Errors: E_NOT_FOUND, E_EXISTS. */
  restore: Call<{ restore: string }, { path: Path }>;
}

export interface Draft {
  path: Path;
  text: string;
  mark: boolean;
  /** What the text was made from; null for a file that was never saved. When the file has another version now, both have to be shown. */
  version: Version | null;
}

/** Text that is not saved, kept outside of the folder, also after a crash. */
export interface DraftCalls {
  save: Call<Draft, Nothing>;
  list: Call<Nothing, { drafts: Draft[] }>;
  drop: Call<{ path: Path }, Nothing>;
}

export interface Found {
  path: Path;
  /** From 1 */
  line: number;
  /** The line, or 500 characters around the first hit */
  text: string;
  /** Places in `text`, in units of UTF-16 as in JavaScript: from, to */
  marks: [number, number][];
}

export interface SearchCalls {
  /**
   * In files of text that Git does not ignore, `ignored: true` for all. The hits come in `search.found`, all of them before the answer. `more`: it ended
   * at 10,000 hits. A wrong expression: E_INPUT, with data { reason: "pattern" }.
   */
  run: Call<
    { tag: Tag; text: string; regex?: boolean; case?: boolean; word?: boolean; include?: string[]; exclude?: string[]; ignored?: boolean },
    { files: number; hits: number; more: boolean }
  >;
}

// ---- Programs

/** Of the parser, of the checker, or of the run. */
export interface Problem {
  /** `P...`, `C...` or `R...`: tandalang.dev explains each one. */
  code: string;
  message: string;
  /** From 1, or null when it has no place */
  line: number | null;
  column: number | null;
  fix: string | null;
  /** The file that line and column are in, when it is not the one that was asked about: one that the program uses */
  file?: Path;
}

export interface Change {
  path: Path;
  /** Where it was, of a move */
  from?: Path;
  kind: "create" | "edit" | "delete" | "move";
  added: number;
  removed: number;
  /** Unified, as Git shows it. Two sides are made from it. "": not text. null: all diffs together are over 4 MB. */
  diff: string | null;
}

/** A program that fails is an answer and not an error: the call did what was asked. */
export interface Ended {
  ok: boolean;
  /** Its result as text, "" when there is none. */
  value: string;
  /** What `print` wrote, the first 1 MB. The same lines came in `program.printed`. */
  printed: string;
  /** Of a plan: what it would change. Of a run: what it changed. Empty when it failed. */
  changes: Change[];
  problems: Problem[];
  /** Programs that it started. What those did is not taken back, by an error or by undo. */
  ran: string[];
  milliseconds: number;
  /** It ran as native code, in a process of its own. Not there: in the interpreter. */
  native?: boolean;
}

export interface Tested {
  name: string;
  /** Of the test in the file, from 1 */
  line: number;
  ok: boolean;
  printed: string;
  problem: Problem | null;
}

/** `text` is what runs, as the person sees it, also when it is not saved. `path` is its name. */
export interface Program {
  tag: Tag;
  path: Path;
  text: string;
}

/**
 * All of them need trust (E_TRUST). When the program declares more than what is allowed in this folder, the event `permissions.asked` comes and
 * the call waits for the answer. After a no: E_DENIED. One at a time: E_BUSY.
 */
export interface ProgramCalls {
  /** Runs it and writes nothing. A program that starts others or sends a POST ends with R011 here: what those do cannot be known before. */
  plan: Call<Program, Ended>;
  /** Runs it. It does not do the plan again word by word: when files changed in between, its changes can be others. */
  run: Call<Program, Ended>;
  /** Each result also comes in `program.tested`. Changes of files are taken back. `problems`: the program was refused and no test ran. */
  test: Call<Program, { tests: Tested[]; problems: Problem[]; native?: boolean }>;
  /** Takes back the last run that wrote, also one of the command `tanda`. E_NOT_FOUND: there is none. E_CHANGED: a file changed after it. */
  undo: Call<Nothing, { changes: Change[] }>;
}

// ---- Debugger

export interface DebugVar {
  name: string;
  typeName: string;
  valueText: string;
}

export interface DebugFrame {
  fnName: string;
  line: number;
  column: number;
  vars: DebugVar[];
}

export interface DebugStopped {
  tag: Tag;
  path: Path;
  line: number;
  column: number;
  depth: number;
  reason: "breakpoint" | "step" | string;
  frames: DebugFrame[];
}

export interface DebugEnded {
  tag: Tag;
  path: Path;
  ok: boolean;
  value: string;
  printed: string;
  problems: Problem[];
  milliseconds: number;
}

export interface DebugCalls {
  start: Call<{ tag: Tag; path: Path; text: string; breakpoints: number[] }, { ok: boolean; tag?: Tag; problems?: Problem[] }>;
  breakpoints: Call<{ path?: Path; lines: number[] }, { lines: number[] }>;
  continue: Call<Nothing, { ok: boolean }>;
  stepOver: Call<Nothing, { ok: boolean }>;
  stepIn: Call<Nothing, { ok: boolean }>;
  stepOut: Call<Nothing, { ok: boolean }>;
  stop: Call<Nothing, { ok: boolean }>;
}

// ---- Permissions and trust

export interface Permission {
  kind: "write" | "read" | "exec" | "net" | "listen" | "env" | "lib";
  /** Folders and files, programs, hosts, or variables. Empty: everything of this kind. */
  names: string[];
  /**
   * "folder": it stays inside of the open folder. "outside": it reaches something else. "all": there is no limit, which is true for every program
   * that is started, because that one is not limited by Tanda.
   */
  reach: "folder" | "outside" | "all";
  /** One sentence for the person, written by the engine. Show it as text, whole. */
  words: Record<Language, string>;
}

export interface Question {
  /** Of the call that waits */
  tag: Tag;
  path: Path;
  /** What is missing, and only that */
  permissions: Permission[];
  /** Goes back in permissions.answer. Do not show, keep or log it. */
  token: string;
}

export interface PermissionCalls {
  /** "once": for this run. "folder": also for later ones here, of any program. Errors: E_TOKEN. */
  answer: Call<{ token: string; answer: "no" | "once" | "folder" }, Nothing>;
  /** What is remembered for this folder */
  list: Call<Nothing, { permissions: (Permission & { id: string })[] }>;
  /** Without `id`: all of them */
  forget: Call<{ id?: string }, Nothing>;
}

export interface TrustCalls {
  /** Makes the question. Only after the person did something that needs trust, or pressed the button for it. */
  ask: Call<Nothing, { folder: Folder; words: Record<Language, string>; token: string }>;
  /** Errors: E_TOKEN. */
  answer: Call<{ token: string; trust: boolean }, { folder: Folder }>;
  /** Stops all that runs, and forgets the permissions too. */
  forget: Call<Nothing, { folder: Folder }>;
}

// ---- Language server

/**
 * Messages of the Language Server Protocol, whole, as objects. The address of `src/a.tanda` is `file:///src/a.tanda`, each part through
 * encodeURIComponent: the server reads no files, and so it never learns the real place.
 */
export interface LanguageCalls {
  /** Starts it, or starts it again. The screen sends `initialize` and opens its files. */
  start: Call<Nothing, Nothing>;
  /** Answers come in `language.message`. Errors: E_ENDED. */
  send: Call<{ message: object }, Nothing>;
  stop: Call<Nothing, Nothing>;
  /** What is wrong with a program or a view, together with the files of the folder that it uses. Needs no language server and no trust. */
  check: Call<{ path: Path; text: string }, { problems: Problem[] }>;
}

// ---- Terminal

export interface TerminalCalls {
  /** The shell of the settings, in `path` or in the folder. Needs trust. At most 8: E_BUSY. */
  open: Call<{ columns: number; rows: number; path?: Path }, { terminal: string }>;
  write: Call<{ terminal: string; text: string }, Nothing>;
  resize: Call<{ terminal: string; columns: number; rows: number }, Nothing>;
  /** The screen has drawn this many bytes. With over 1 MB not drawn the engine stops reading, and the program in the terminal waits. */
  taken: Call<{ terminal: string; bytes: number }, Nothing>;
  /** Stops what runs in it. */
  close: Call<{ terminal: string }, Nothing>;
}

// ---- Settings and texts

export type UiFont = "Inter" | "Geist" | "Figtree" | "System UI";
export type CodeFont = "JetBrains Mono" | "Fira Code" | "Geist Mono" | "IBM Plex Mono" | "Source Code Pro" | "Roboto Mono" | "Inconsolata" | "System Mono";
export type AiProvider = "off" | "ollama" | "openai" | "anthropic" | "gemini";

/** Of the person, outside of every folder. A folder has no settings. */
export interface Settings {
  /** "auto": of the window or the system */
  language: "auto" | Language;
  theme: "auto" | "light" | "dark";
  /** Percent, 80 to 200 */
  textSize: number;
  /** The id of one of `shells` */
  shell: string;
  /** 1 to 3600 */
  runSeconds: number;
  /** 1 to 64: requests that a server of a run answers at once, those whose handlers change nothing. As `tanda --workers`. */
  workers?: number;
  /** Run and test as `tanda --native`, where Tanda can do that, in a process of its own. Not there: no. Plan and debugger never. */
  native?: boolean;
  /** May `tanda mcp --ide` show agents what is open here? Not there: no. */
  agents?: boolean;
  uiFont?: UiFont;
  codeFont?: CodeFont;
  ligatures?: boolean;
  /** Window opacity percentage, 50 to 100. */
  opacity?: number;
  /** Enable window backdrop blur when opacity < 100. */
  blur?: boolean;
  /** Instant offline inline suggestions and optional AI completions. */
  inlineSuggestions?: boolean;
  aiProvider?: AiProvider;
  aiModel?: string;
  aiUrl?: string;
}

export interface AiCalls {
  complete: Call<{ path: Path; prefix: string; suffix: string }, { suggestion: string | null; source: "ai" | "off" }>;
  status: Call<Nothing, { provider: AiProvider; model: string; url: string; hasKey: boolean }>;
  setKey: Call<{ key: string }, { hasKey: boolean }>;
  test: Call<Nothing, { ok: boolean; message: string }>;
}

export interface SettingsCalls {
  /** `shells` are found by the engine. No path of a program can be written into the settings from here. */
  get: Call<Nothing, { settings: Settings; shells: { id: string; name: string }[] }>;
  /** Only what is named changes. A wrong value changes nothing: E_INPUT. */
  set: Call<{ settings: Partial<Settings> }, { settings: Settings }>;
}

export interface Agent {
  id: string;
  name: string;
  /** Its settings in this folder */
  path: Path;
  /** They have `tanda mcp --ide` already. */
  ready: boolean;
}
export interface AgentCalls {
  /** `sharing` is the setting `agents`. */
  list: Call<Nothing, { agents: Agent[]; sharing: boolean }>;
  /** What would change in its settings. Nothing is written. An empty `diff`: all is there already. E_EXISTS: there is a server with this name that the engine does not change. */
  show: Call<{ agent: string }, { agent: string; path: Path; diff: string; words: Record<Language, string>; token: string }>;
  /** Writes what was shown, and turns the setting `agents` on. E_CHANGED: the file is another one now. */
  write: Call<{ token: string }, { path: Path }>;
  /** What the person has open: for agents, when the setting allows it. Lines and columns begin at 1. */
  look: Call<{ path: Path | null; line?: number; column?: number; selected?: string; unsaved?: boolean }, Nothing>;
}
export interface TextCalls {
  /** The texts of the engine: `error.E_...` for every code. The screen has its own for the rest. */
  get: Call<{ language: Language }, { language: Language; texts: Record<string, string> }>;
}

// ---- Events

export interface HostEvents {
  /** Opened, closed, trusted or not any more */
  "folder.changed": { folder: Folder | null };
  /** Something else than this screen changed them. null: so many that everything has to be read again. */
  "files.changed": { paths: Path[] | null };
  "search.found": { tag: Tag; found: Found[] };
  "program.printed": { tag: Tag; lines: string[] };
  "program.tested": { tag: Tag; test: Tested };
  "debug.stopped": DebugStopped;
  "debug.ended": DebugEnded;
  "permissions.asked": Question;
  /** The question is over without an answer: the call was cancelled or the folder closed. */
  "permissions.closed": { tag: Tag };
  "language.message": { message: any };
  /** It died. It is not started again by itself. */
  "language.ended": Nothing;
  /** `bytes` is what `taken` counts. The text never ends inside of a character. */
  "terminal.data": { terminal: string; text: string; bytes: number };
  /** null: it was stopped */
  "terminal.ended": { terminal: string; code: number | null };
  "settings.changed": { settings: Settings };
}

export interface About {
  protocol: number;
  /** Version of Tanda */
  tanda: string;
  system: "windows" | "linux" | "macos" | string;
  /** What works in this version, such as "files.read". The screen shows nothing for what is missing. */
  methods: string[];
  /** As in protocol.json */
  limits: Record<string, number>;
}

export interface Host {
  about: About;
  folder: FolderCalls;
  files: FileCalls;
  drafts: DraftCalls;
  search: SearchCalls;
  program: ProgramCalls;
  debug: DebugCalls;
  permissions: PermissionCalls;
  trust: TrustCalls;
  language: LanguageCalls;
  terminal: TerminalCalls;
  agents: AgentCalls;
  settings: SettingsCalls;
  ai: AiCalls;
  texts: TextCalls;
  /** The answer takes the listener away. An event that nobody wants is dropped. */
  on<Name extends keyof HostEvents>(name: Name, listener: (data: HostEvents[Name]) => void): () => void;
  /** Resolves when the engine is gone, for whatever reason. Afterwards every call rejects with E_ENDED. */
  ended: Promise<void>;
}

// ---- The screen

export interface MountOptions {
  /** Of the window around it. The setting wins when it is not "auto". */
  language?: Language;
}

export interface Screen {
  /** Shows a file of the open folder. Line and column from 1. Errors as of files.read. */
  open(place: { path: Path; line?: number; column?: number }): Promise<void>;
  /** Gives the keyboard to the editor. */
  focus(): void;
  /**
   * The window wants to close. When something is not saved or a program runs, the screen asks the person. false: the person stays, or a file could
   * not be saved. After true comes `dispose`.
   */
  leave(): Promise<boolean>;
  /** Keeps what is not saved as drafts, closes what this screen started, and leaves the element empty. It does not end the host. */
  dispose(): Promise<void>;
}

export type Mount = (element: HTMLElement, host: Host, options?: MountOptions) => Screen;
