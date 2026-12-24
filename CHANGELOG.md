# Changelog

What somebody who uses Tanda notices. The newest version is on top, and its text becomes the text of the release. **Breaking** marks what makes a program that worked stop working, with what to write now.
Until 1.0, a new middle number (0.3) may break programs, and a new last number (0.2.1) does not.

## Unreleased

- The language, the command `tanda`, the MCP server with the tools `tanda` and `tanda_undo`, the website, and a benchmark with 20 tasks. It comes from an experiment with the name AI Lang, and version 0.1 of that had
  another syntax: its programs do not run here.
- Reports with a fixed form, and `tools/feedback.py`, which runs the program of a report.
- `sort`, `min`, `max`, `sort_by`, `min_by` and `max_by` put NaN after every other Float, whatever its sign. Before, `0.0 / 0.0` came first on some processors and last on others, and `max(1.0, 0.0 / 0.0)` was `1.0` or
  NaN. `==`, `<` and `unique` are the same as before.
- `<` and its relatives on tuples and lists in a `const` give what they give in the rest of the program when there is a NaN or -0.0 inside.
