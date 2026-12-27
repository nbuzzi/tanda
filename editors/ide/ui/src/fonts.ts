// Selectable UI and code font stacks, matching the locally bundled @font-face declarations in fonts.css.
import type { AiProvider, CodeFont, UiFont } from "./host";

export const UI_FONT_STACKS: Record<UiFont, string> = {
  Inter: '"Tanda Inter", system-ui, -apple-system, "Segoe UI", sans-serif',
  Geist: '"Tanda Geist", system-ui, -apple-system, "Segoe UI", sans-serif',
  Figtree: '"Tanda Figtree", system-ui, -apple-system, "Segoe UI", sans-serif',
  "System UI": 'system-ui, -apple-system, "Segoe UI", sans-serif',
};

export const CODE_FONT_STACKS: Record<CodeFont, string> = {
  "JetBrains Mono": '"Tanda JetBrains Mono", ui-monospace, "Cascadia Code", Consolas, monospace',
  "Fira Code": '"Tanda Fira Code", ui-monospace, "Cascadia Code", Consolas, monospace',
  "Geist Mono": '"Tanda Geist Mono", ui-monospace, "Cascadia Code", Consolas, monospace',
  "IBM Plex Mono": '"Tanda IBM Plex Mono", ui-monospace, "Cascadia Code", Consolas, monospace',
  "Source Code Pro": '"Tanda Source Code Pro", ui-monospace, "Cascadia Code", Consolas, monospace',
  "Roboto Mono": '"Tanda Roboto Mono", ui-monospace, "Cascadia Code", Consolas, monospace',
  Inconsolata: '"Tanda Inconsolata", ui-monospace, "Cascadia Code", Consolas, monospace',
  "System Mono": 'ui-monospace, "Cascadia Code", Consolas, monospace',
};

export const UI_FONT_LIST = Object.keys(UI_FONT_STACKS) as UiFont[];
export const CODE_FONT_LIST = Object.keys(CODE_FONT_STACKS) as CodeFont[];

export const OPACITY_PRESETS: { id: string; value: number }[] = [
  { id: "solid", value: 100 },
  { id: "soft", value: 90 },
  { id: "clear", value: 80 },
  { id: "glass", value: 68 },
];

export const AI_PROVIDER_DEFAULTS: Record<Exclude<AiProvider, "off">, { model: string; url: string }> = {
  ollama: { model: "qwen2.5-coder:1.5b", url: "http://127.0.0.1:11434" },
  openai: { model: "gpt-4o-mini", url: "https://api.openai.com/v1" },
  anthropic: { model: "claude-3-5-haiku-latest", url: "https://api.anthropic.com" },
  gemini: { model: "gemini-2.0-flash", url: "https://generativelanguage.googleapis.com" },
};

export const uiFontStack = (name?: UiFont) => UI_FONT_STACKS[name && name in UI_FONT_STACKS ? name : "Inter"];
export const codeFontStack = (name?: CodeFont) => CODE_FONT_STACKS[name && name in CODE_FONT_STACKS ? name : "JetBrains Mono"];
