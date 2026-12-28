// Five inks. Every pair of ink and band has a contrast of at least 4.5.
const theme = (name, type, c) => ({
  name,
  type,
  colors: { "editor.background": c.band, "editor.foreground": c.ink },
  tokenColors: [
    [["comment", "punctuation.definition.comment"], c.quiet, "italic"],
    [["string", "constant.character.escape", "markup.inline.raw"], c.string],
    [["constant.numeric", "constant.language"], c.string],
    [["keyword", "storage", "keyword.control", "storage.type", "storage.modifier"], c.key, "bold"],
    [["keyword.operator", "punctuation"], c.soft, ""],
    [["entity.name.type", "support.type", "entity.name.class"], c.type],
    [["support.function.effect", "entity.name.tag"], c.touch, "bold"],
    [["entity.name.function", "support.function", "variable"], c.ink],
    [["meta.interpolation", "meta.embedded"], c.ink],
    [["markup.inserted"], c.key],
    [["markup.deleted"], c.touch],
    [["support.type.property-name", "entity.other.attribute-name"], c.type],
  ].map(([scope, foreground, fontStyle]) => ({ scope, settings: { foreground, ...(fontStyle !== undefined && { fontStyle }) } })),
});

export const light = theme("tanda-light", "light", {
  band: "#f6f8fa", ink: "#1f2328", soft: "#4b5563", quiet: "#57606a", key: "#6d28d9", string: "#9a3412", type: "#1d4ed8", touch: "#be185d",
});
export const dark = theme("tanda-dark", "dark", {
  band: "#161b22", ink: "#e6edf3", soft: "#9ca3af", quiet: "#8b949e", key: "#c084fc", string: "#f5b971", type: "#79c0ff", touch: "#f472b6",
});
