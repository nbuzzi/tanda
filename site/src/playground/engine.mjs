// The door to crates/playground: a request goes in, an answer comes out. Runs in the worker of the playground and in Node, for the tests.
// It knows nothing of the page.

const encoder = new TextEncoder();
const decoder = new TextDecoder();
/** Half of a letter, which JavaScript can have in a text, is not allowed in JSON. */
const whole = (_, value) => (typeof value === "string" && value.toWellFormed ? value.toWellFormed() : value);

/** An error that the module could not answer itself, in the form of its answers. */
const failed = (msg) => ({ ok: false, out: "", error: `R009 ${msg}`, problems: [{ code: "R009", msg }], broke: true });

/** Why WebAssembly ended in the middle. What it had in memory is lost, and the next request gets a new one. */
function why(error, text) {
  // V8 and WebKit say RangeError, Firefox InternalError. A trap at an address outside is the end of the stack that is in memory.
  if (error instanceof RangeError || error?.name === "InternalError" || /out of bounds/.test(error?.message)) {
    return "this is nested too deep for a browser, and the command tanda may have room for it";
  }
  if (text) return `error inside of tanda: ${text}`;
  return "the program needs more memory than a page has, which is 1 GB at most";
}

/**
 * Makes an engine from a compiled WebAssembly.Module.
 * @returns {(request: object) => object} What `answer` in crates/playground/src/lib.rs says, and `ms`, the time that it took.
 */
export function engine(module) {
  let wasm;
  let broke = "";
  let last = 0;

  const text = (at, length) => decoder.decode(new Uint8Array(wasm.memory.buffer, at, length));
  const imports = {
    tanda: {
      // The clock of a computer can be put back, and `performance` cannot.
      clock: () => (last = Math.max(last, performance.timeOrigin + performance.now())),
      broke: (at, length) => (broke = text(at >>> 0, length >>> 0)),
    },
  };

  return (request) => {
    const start = performance.now();
    broke = "";
    let answer;
    try {
      wasm ??= new WebAssembly.Instance(module, imports).exports;
      const bytes = encoder.encode(JSON.stringify(request, whole));
      const room = wasm.tanda_room(bytes.length) >>> 0;
      // Each call may move the memory, so it is looked up again.
      new Uint8Array(wasm.memory.buffer, room, bytes.length).set(bytes);
      const at = wasm.tanda_answer(room, bytes.length) >>> 0;
      const length = new DataView(wasm.memory.buffer).getUint32(at, true);
      answer = JSON.parse(text(at + 4, length));
      wasm.tanda_free(at);
      // Memory never gets smaller again: after a program that took much, the next one starts with a new one.
      if (wasm.memory.buffer.byteLength > 256 * 1024 * 1024) wasm = undefined;
    } catch (error) {
      answer = failed(why(error, broke));
      wasm = undefined;
    }
    answer.ms = performance.now() - start;
    return answer;
  };
}
