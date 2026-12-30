# Terminal output

This synthetic progress example shows how much work finished and how much passed. Both progress numbers use the planned total. Saved reports keep the population recorded for each measure.

```text
Completed 59/60 [98.3%]  Passed 58/60 [96.7%]
```

## Rust developer reference

Use [Layout and Mark](../crates/agentcarousel/src/cli/view/layout.rs) for human text. Pass raw text once. The renderer escapes controls and directional overrides before adding styles. Commands and rate values stay intact even if the terminal must scroll. Use short labels and wrap prose separately.

| Interface | Inputs and result |
| --- | --- |
| `Layout::stdout()`, `Layout::stderr()` | Read the destination again for each draw. Width is in display cells. Below 60, fields stack. From 60 through 99, prior values follow on another line. At 100 or more, comparisons share a line when they fit. |
| `Layout::plain(width)` | Supply a width in cells for static Unicode text. No terminal detection or color. Escape the resulting text for its destination, including HTML. |
| `heading`, `command`, `identifier`, `metadata` | Each accepts one string. Headings and commands use bold cyan, identifiers magenta and metadata dim text. The terminal palette supplies light and dark shades. |
| `status(mark, text)` | Pair a required message with Pass ✓, Fail ✗, Warn ⚠, Review ?, Proposed +, Duplicate = or Compare →. Review covers unknown results. Compare indicates direction only. |
| `field(label, value, previous)` | Supply a label and one atomic value. Use `None` when there is no baseline. Only compare compatible populations. A signed change in percentage points uses the unrounded rates. |
| `rate(n, d)` | Two unsigned 64-bit counts in the same units. Zero population or a numerator above the population gives — or ASCII N/A. Check the source counts before retrying. |
| `Layout::decimal(score)` | A finite f32 from zero through one. Uses the shortest round-trip decimal. Outside this range return `None` and report the score as unavailable. |
| `progress(done, passed, planned)` | Three execution counts. Require a positive plan and passed ≤ done ≤ planned. Suppress invalid frames and check the plan. Replay starts at zero, accepts successive one-based positions per case and ignores unknown, duplicate or out-of-order events. Skips advance position only. |

Round once to a tenth of a percent, half up. Drop a trailing zero. Display a positive value rounding to zero as `>0%` and an incomplete value rounding to 100 as `<100%`. Leave IDs, counts and ordinal positions alone.

```rust
let ui = Layout::plain(80);
assert_eq!(ui.rate(79, 80), "79/80 [98.8%]");
assert_eq!(ui.progress(8, 9, 10), None);
```

The snippet uses the internal Layout type. Run these examples inside the crate with `cargo test --frozen -p agentcarousel --lib rates_and_rejected_counts`. Run `terminal_snapshots` with the same command to check widths and styles.

## Streams

Use stdout for results and stderr for interactive progress. Keep raw numeric fields in JSON and evidence. Suppress replay progress in CI, quiet mode, JSON and when either stream is redirected.

The CLI's `[output] color` setting defaults to `auto`. Use `always` to enable color on terminals or `never` to disable it. `NO_COLOR` and `--no-color` take precedence. Plain status labels include `[PASS]`, `[FAIL]`, `[WARN]` and `[REVIEW]`. The shared renderer uses ASCII marks in C and POSIX locales and on dumb terminals. Preserve the user's original Unicode names.
