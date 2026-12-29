// What `tanda check --json` answers. No part of the editor is used here, so that it can be tested without one.
export type Mistake = { code: string; line: number; column: number; msg: string; file: string; fix?: string };

/** The mistakes, or undefined for an answer that is none: an older program, or one that was stopped. */
export function read(out: string): Mistake[] | undefined {
  try {
    const answer = JSON.parse(out);
    if (answer.ok === true) return [];
    if (!Array.isArray(answer.errors)) return;
    return answer.errors.map((e: Record<string, unknown>) => ({
      code: String(e.code ?? ""),
      line: Math.max(1, Number(e.line) || 1),
      column: Math.max(1, Number(e.column) || 1),
      msg: String(e.msg ?? ""),
      file: String(e.file ?? ""),
      fix: typeof e.fix === "string" ? e.fix : undefined,
    }));
  } catch {
    return;
  }
}

/** Where a mistake stands in its line, in the units of an editor: from its column, which counts letters, to the end of the word there. */
export function place(line: string, column: number): [number, number] {
  const from = [...line].slice(0, column - 1).join("").length;
  const word = /^(?:@?\w+|<\/?\w+|\s*\S)/.exec(line.slice(from))?.[0].length ?? 0;
  return [from, from + word];
}
