// What the layout says about the project. The pages have the name in their own texts.
export const name = "Tanda";
export const url = "https://tandalang.dev";
export const repo = "https://github.com/nbuzzi/tanda";
export const version = "0.2";

/**
 * THE SWITCH. True from the day on which a visitor can open the repository and get the command `tanda`, and not before.
 * While it is false no page links to the repository or tells a visitor to install something: `src/lib/switch.mjs` takes these parts
 * out of the pages, and the pages in `needsCommand` say above their text that the command cannot be had yet.
 */
export const open = false;

/** Pages about the command itself. A reader needs it to do what they say. */
export const needsCommand = ["first-program", "agents", "command", "mcp"];
