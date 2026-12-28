// A program with its files: the names that files may have, and the form that fits into an address.

/** The program in the list of files. It is not a file of the project, so no file may have its name. */
export const PROGRAM = "program.tanda";
/** What an address may unpack to. */
const LARGEST = 8 << 20;

/** A path as crates/playground takes it, or undefined. */
export function plain(path) {
  const parts = [];
  if (path.startsWith("/") || /[\0\\]/.test(path)) return undefined;
  for (const part of path.trim().split("/")) {
    if (part === "" || part === ".") continue;
    if (part !== "..") parts.push(part);
    else if (parts.pop() === undefined) return undefined;
  }
  return parts.join("/") || undefined;
}

/** Why a file cannot have this name: "bad", "taken", "folder", or undefined when it can. */
export function wrongName(path, others) {
  const name = plain(path);
  if (!name) return "bad";
  if (name === PROGRAM || others.includes(name)) return "taken";
  if (others.some((other) => other.startsWith(`${name}/`) || name.startsWith(`${other}/`))) return "folder";
}

/** Takes only what a project has, from an address or from what the browser kept. Undefined when it is something else. */
export function readProject(data) {
  if (typeof data?.source !== "string") return undefined;
  const files = [];
  // Not wrongName for each: an address with very many files would stop the page.
  const names = new Set([PROGRAM]);
  const folders = new Set();
  for (const file of Array.isArray(data.files) ? data.files : []) {
    const text = typeof file?.text === "string" ? { text: file.text } : typeof file?.base64 === "string" ? { base64: file.base64 } : undefined;
    const path = typeof file?.path === "string" ? plain(file.path) : undefined;
    if (!text || !path || names.has(path) || folders.has(path)) return undefined;
    for (let end = path.indexOf("/"); end > 0; end = path.indexOf("/", end + 1)) {
      const folder = path.slice(0, end);
      if (folder !== PROGRAM && names.has(folder)) return undefined;
      folders.add(folder);
    }
    names.add(path);
    files.push({ path, ...text });
  }
  return {
    source: data.source,
    files,
    ...(typeof data.args === "string" && data.args && { args: data.args }),
    ...(typeof data.stdin === "string" && data.stdin && { stdin: data.stdin }),
  };
}

async function through(bytes, stream) {
  const reader = new Blob([bytes]).stream().pipeThrough(stream).getReader();
  const parts = [];
  let size = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    size += value.length;
    if (size > LARGEST) {
      await reader.cancel();
      throw new Error("too large");
    }
    parts.push(value);
  }
  return new Uint8Array(await new Blob(parts).arrayBuffer());
}

/** The project as letters that an address may have. */
export async function pack(project) {
  const bytes = await through(new TextEncoder().encode(JSON.stringify(project)), new CompressionStream("deflate-raw"));
  let text = "";
  for (let i = 0; i < bytes.length; i += 8192) text += String.fromCharCode(...bytes.subarray(i, i + 8192));
  return btoa(text).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

/** Undefined when the text is not a project, or not all of it. */
export async function unpack(text) {
  try {
    const bytes = Uint8Array.from(atob(text.replace(/-/g, "+").replace(/_/g, "/")), (letter) => letter.charCodeAt(0));
    return readProject(JSON.parse(new TextDecoder().decode(await through(bytes, new DecompressionStream("deflate-raw")))));
  } catch {
    return undefined;
  }
}
