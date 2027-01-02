# Terminal output

Progress counts completed and passing executions against the plan. For example, one failure and one pending execution give the following display.

```text
Completed 59/60 [98.3%]  Passed 58/60 [96.7%]
```

Use `--json` for raw numbers, `--no-color` or `NO_COLOR` for plain text. Results go to stdout and interactive progress to stderr. CI, quiet mode, JSON and redirection suppress replay progress.

## Watch a synthetic fixture run

On Unix, open a second terminal under the same account. From the repository root, run the viewer.

```sh
cargo run --locked -p agentcarousel --example live_view
```

In the AGC terminal, set `export AGENTCAROUSEL_WORKLOAD=synthetic` and inspect `agc run --dry-run`. Use public synthetic fixtures only. To disable display, set `AGENTCAROUSEL_LIVE_VIEW=0` and review the updated plan.

The viewer shows prompts, completed answers and judge explanations. Use ↑/↓ to scroll, **f** to catch up, **p** to pause playback, **c** to clear and **q** to quit. Playback leaves evaluation running. A disconnected or slow viewer can miss events. Check the run for the verdict.

The private Unix socket `~/.agc-live/view.sock` accepts one call per connection. Two newline-delimited JSON records carry the stage, model, trial coordinates and ordered role/text pairs, then a reply such as `{"answer":"Hello"}`. The viewer writes no transcript. Terminal capture and history are separate. Discovery, tools and offline replay send no events.

## Rust developer reference

[Layout](../crates/agentcarousel/src/cli/view/layout.rs) escapes controls before styling. Pass plain text once. Escape HTML separately.

| Method | Behavior |
| --- | --- |
| `stdout()`, `stderr()`, `plain(width)` | Measure display cells. Stack below 60. Compare side by side from 100 when space permits. Plain uses Unicode without color. |
| `heading`, `command`, `identifier`, `metadata` | Bold cyan headings and commands, magenta IDs, dim metadata. |
| `status(mark, text)` | Pair ✓ Pass, ✗ Fail, ⚠ Warn, ? Review, + Proposed, = Duplicate or → Compare with words. ASCII fallback for C, POSIX or dumb terminals. |
| `field(label, value, previous)` | Omit previous with `None`. Compare compatible populations only. |
| `rate(n, d)`, `decimal(score)` | Unsigned counts or finite fraction in [0, 1]. Invalid counts or zero denominator give —. Invalid fractions return `None`. |
| `progress(done, passed, planned)` | Require a positive plan and passed ≤ done ≤ planned. Invalid frames return `None`. |

Round once, half up, to a tenth of a percent. Drop trailing zeros. Preserve extremes with `>0%` and `<100%`.

```rust
let ui = Layout::plain(80);
assert_eq!(ui.rate(79, 80), "79/80 [98.8%]");
assert_eq!(ui.progress(8, 9, 10), None);
```
