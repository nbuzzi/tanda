// One worker, and a new one when the old one was ended: by the person, or because it took too long.

/** The language stops a program itself after 10 seconds. This is for what it cannot stop, such as taking a lot of memory at once. */
const LONGEST = 13_000;

export function runner(url) {
  let worker;
  let module;
  let count = 0;
  let waiting = new Map();

  function start() {
    worker = new Worker(new URL("./worker.mjs", import.meta.url), { type: "module" });
    worker.onmessage = ({ data }) => {
      if (data.module) module = data.module;
      else if (data.failed) end({ ended: "load", why: data.failed });
      else {
        const { done, timer } = waiting.get(data.id) ?? {};
        clearTimeout(timer);
        waiting.delete(data.id);
        done?.(data.answer);
      }
    };
    worker.onerror = (event) => {
      event.preventDefault();
      end({ ended: "load", why: event.message ?? "" });
    };
    worker.postMessage({ start: { url, module } });
  }

  /** Ends the worker. Everything that waits for it gets this answer. */
  function end(answer) {
    worker?.terminate();
    worker = undefined;
    const all = waiting;
    waiting = new Map();
    for (const { done, timer } of all.values()) {
      clearTimeout(timer);
      done(answer);
    }
  }

  return {
    /** What crates/playground answers, or `{ended: "stop" | "time" | "load"}`. */
    ask(request) {
      if (!worker) start();
      return new Promise((done) => {
        const id = ++count;
        // Loading may be slow, and does not count.
        const watch = () => setTimeout(() => (module ? end({ ended: "time" }) : (waiting.get(id).timer = watch())), LONGEST);
        waiting.set(id, { done, timer: watch() });
        worker.postMessage({ id, request });
      });
    },
    stop: () => end({ ended: "stop" }),
  };
}
