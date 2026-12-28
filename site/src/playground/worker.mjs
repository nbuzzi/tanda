// Runs the language apart from the page, so that the page never waits for it and can end it. runner.mjs starts it.
import { engine } from "./engine.mjs";

let ask;

async function load({ url, module }) {
  if (!module) {
    const answer = await fetch(url);
    if (!answer.ok) throw new Error(`${url}: ${answer.status}`);
    // Not compileStreaming: it wants a type that not every host sends.
    module = await WebAssembly.compile(await answer.arrayBuffer());
  }
  ask = engine(module);
  // The next worker, after this one was ended, does not have to load it again.
  postMessage({ module });
}

let ready;
onmessage = async ({ data }) => {
  if (data.start) {
    ready = load(data.start);
    ready.catch((error) => postMessage({ failed: String(error?.message ?? error) }));
    return;
  }
  try {
    await ready;
  } catch {
    return;
  }
  postMessage({ id: data.id, answer: ask(data.request) });
};
