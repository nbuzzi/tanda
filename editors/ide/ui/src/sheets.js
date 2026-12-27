// @ts-check
// In place of a <style> element inside of a shadow root: an empty element that keeps its text in an adopted style sheet, which every content
// policy allows. build.mjs puts it into xterm.js.

export function style() {
  const element = document.createElement("i");
  element.hidden = true;
  const sheet = new CSSStyleSheet();
  /** @type {ShadowRoot | Document | null} */
  let root = null;
  let text = "";
  Object.defineProperty(element, "textContent", {
    get: () => text,
    set(/** @type {string} */ now) {
      text = now;
      sheet.replaceSync(now);
      const here = element.getRootNode();
      if (root || !(here instanceof ShadowRoot || here instanceof Document)) return;
      root = here;
      root.adoptedStyleSheets = [...root.adoptedStyleSheets, sheet];
    },
  });
  element.remove = () => {
    if (root) root.adoptedStyleSheets = root.adoptedStyleSheets.filter((one) => one !== sheet);
    root = null;
    Element.prototype.remove.call(element);
  };
  return element;
}

/** @param {HTMLElement} element @param {string} text */
export function set(element, text) {
  element.style.cssText = text;
}
