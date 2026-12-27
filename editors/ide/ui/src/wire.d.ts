import type { About, Folder, Host } from "./host";

/** Lines of JSON between the page and `tanda ide-server`. The program around the page brings it. */
export interface Transport {
  /** One message without its end of line. It may throw when the other side is gone. */
  send(line: string): void;
  /** Called once. `line` gets each message, `ended` comes once, when no more will come. */
  receive(line: (text: string) => void, ended: () => void): void;
  /** What the program around the page got as the answer to its `hello` */
  about: About;
  /** Shows the dialog for folders and opens the folder, both in the program around the page */
  choose(): Promise<Folder | null>;
}

export function connect(transport: Transport): Host;
