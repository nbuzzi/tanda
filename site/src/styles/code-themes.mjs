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
  band: "#e4f0e7", ink: "#14251d", soft: "#44594e", quiet: "#53685d", key: "#07603c", string: "#834400", type: "#1c4e8c", touch: "#a3164a",
});
export const dark = theme("tanda-dark", "dark", {
  band: "#17221d", ink: "#dde8e1", soft: "#a5b7ad", quiet: "#8ea297", key: "#83cfa7", string: "#e3b56e", type: "#97bdec", touch: "#f29bb5",
});
