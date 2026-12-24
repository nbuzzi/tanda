// @ts-check
// Makes the object `host` from lines of JSON.
import { groups, hostError, listeners } from "./calls.js";

/** @type {typeof import("./wire").connect} */
export function connect(transport) {
  /** @type {Map<number, { resolve: (value: any) => void, reject: (error: any) => void }>} */
  const waiting = new Map();
  const { on, tell } = listeners();
  let last = 0;
  let gone = false;
  const lost = () => hostError("E_ENDED", "the engine has ended");
  /** @type {() => void} */
  let finish = () => {};
  const ended = /** @type {Promise<void>} */ (new Promise((resolve) => (finish = resolve)));

  /** @param {string} text */
  function take(text) {
    const message = JSON.parse(text);
    if (typeof message.event === "string") return tell(message.event, message.data);
    const call = waiting.get(message.id);
    // Without an id the engine could not read a line of ours, and nobody waits for that answer.
    if (!call) return console.error("tanda ide-server:", message.error?.message ?? "an answer without a call");
    waiting.delete(message.id);
    if (message.error) call.reject(hostError(message.error.code, message.error.message, message.error.data));
    else call.resolve(message.result);
  }

  transport.receive(take, () => {
    gone = true;
    for (const { reject } of waiting.values()) reject(lost());
    waiting.clear();
    finish();
  });

  /** @type {Parameters<typeof groups>[0]} */
  const ask = (method, input, options) =>
    new Promise((resolve, reject) => {
      const signal = options?.signal;
      if (gone) return reject(lost());
      if (signal?.aborted) return reject(hostError("E_CANCELLED", "cancelled before it began"));
      const id = ++last;
      const stop = () => {
        if (!gone) transport.send(JSON.stringify({ method: "cancel", params: { id } }));
      };
      const after = (/** @type {(value: any) => void} */ then) => (/** @type {any} */ value) => {
        signal?.removeEventListener("abort", stop);
        then(value);
      };
      waiting.set(id, { resolve: after(resolve), reject: after(reject) });
      signal?.addEventListener("abort", stop, { once: true });
      try {
        transport.send(JSON.stringify({ id, method, params: input }));
      } catch {
        const call = waiting.get(id);
        waiting.delete(id);
        call?.reject(lost());
      }
    });

  const all = groups(ask);
  all.folder.choose = async () => ({ folder: await transport.choose() });
  return /** @type {any} */ ({ ...all, about: transport.about, on, ended });
}
