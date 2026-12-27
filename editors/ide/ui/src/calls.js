// @ts-check
// What the real host and the fake one share: errors, the groups of calls, listeners. The names come from the table that the engine reads too.
import protocol from "../../../../crates/ide/protocol.json" with { type: "json" };

/** @param {string} code @param {string} message @param {any} [data] */
export function hostError(code, message, data) {
  return /** @type {import("./host").HostError} */ (Object.assign(new Error(message), { name: "HostError", code, data }));
}

/**
 * The groups of calls: `ask` gets the full name, the input and the options.
 * @param {(method: string, input: any, options?: import("./host").CallOptions) => Promise<any>} ask
 */
export function groups(ask) {
  /** @type {Record<string, any>} */
  const all = {};
  for (const [method, { native }] of Object.entries(/** @type {Record<string, { native?: boolean }>} */ (protocol.methods))) {
    if (native) continue;
    const [group, name] = method.split(".");
    (all[group] ??= {})[name] = (/** @type {any} */ input, /** @type {any} */ options) => ask(method, input ?? {}, options);
  }
  return all;
}

/** Listeners by the name of their event. One that throws does not keep the others from hearing it. */
export function listeners() {
  /** @type {Map<string, Set<(data: any) => void>>} */
  const all = new Map(protocol.events.map((name) => [name, new Set()]));
  return {
    /** @param {string} name @param {(data: any) => void} listener */
    on(name, listener) {
      const set = all.get(name);
      if (!set) throw hostError("E_INPUT", `there is no event ${name}`);
      const own = (/** @type {any} */ data) => listener(data);
      set.add(own);
      return () => void set.delete(own);
    },
    /** @param {string} name @param {any} data */
    tell(name, data) {
      for (const listener of [...(all.get(name) ?? [])]) {
        try {
          listener(data);
        } catch (error) {
          console.error(error);
        }
      }
    },
  };
}
