// The page of the tests. `start` makes a screen with a fake host, and gives both to the test. With `server: true` the messages for the language
// server go to the test, which has a real one.
import { examples } from "../src/examples.ts";
import { fakeHost } from "../src/fake-host.js";
import { mount } from "../src/ide.ts";

const own = /** @type {any} */ (window);
Object.assign(window, {
  /** @param {any} [options] @param {any} [mounting] @param {string} [where] */
  start({ server, examples: which, ...options } = {}, mounting, where = "#ide") {
    if (server) {
      options.language = (/** @type {any} */ message, /** @type {any} */ send) => {
        own.fromServer = send;
        own.toServer(JSON.stringify(message));
      };
    }
    if (which) options.files = { ...Object.fromEntries(examples[/** @type {"en"} */ (which)].flatMap(({ files }) => files)), ...options.files };
    const fake = fakeHost(options);
    const element = /** @type {HTMLElement} */ (document.querySelector(where));
    element.hidden = false;
    const screen = mount(element, fake.host, mounting);
    if (where !== "#ide") return void Object.assign(window, { second: { ...fake, screen } });
    // The same engine with a new screen, as after a crash
    const again = () => void Object.assign(window, { screen: mount(element, fake.host, mounting) });
    Object.assign(window, { ...fake, screen, again });
  },
});
