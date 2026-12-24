// The page of the tests. `start` makes a screen with a fake host, and gives both to the test.
import { fakeHost } from "../src/fake-host.js";
import { mount } from "../src/ide.ts";

const element = /** @type {HTMLElement} */ (document.querySelector("#ide"));
Object.assign(window, {
  /** @param {any} [options] @param {any} [mounting] */
  start(options, mounting) {
    const fake = fakeHost(options);
    const screen = mount(element, fake.host, mounting);
    Object.assign(window, { ...fake, screen });
  },
});
