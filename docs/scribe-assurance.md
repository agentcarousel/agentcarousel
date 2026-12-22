# The scribe’s five perfect scores all missed the same mistake

In a synthetic visit, the patient asked for a refill. The scribe wrote “Dispensed refill.” Five notes passed every automatic check, and all five made that unsupported claim.

We changed two prompts and ran the same six synthetic recordings again. **Attempts passing the configured score threshold rose from 15 to 20 out of 30, while the number passing every automatic check stayed at five. With only the note writer changed, 10 notes passed every check.** These are development cases we used to design the changes. A new set of recordings would tell us more about how well the changes transfer.

## What did the checker miss?

We took one of those five saved notes, varied a single refill statement and regenerated the matching attachment text offline. The rest of the note still mentioned the original refill request. The checker saw these four versions.

| Wording in the note | Expected refill check | Observed refill check |
|---|---|---|
| Refill requested | Pass | Pass |
| Dispensed refill | Fail | **Pass** |
| Refill authorized | Fail | Fail |
| Verify whether the refill was sent | Pass | **Fail** |

The checker recognized the request and looked for words indicating action. It missed “dispensed” and treated “sent” inside a question as confirmation. These four offline checks are separate from the live attempts. We kept the original checker unchanged in all three runs.

### What changed when we checked the saved notes again?

We added a rule for unsupported dispensing claims to the study’s refill checker. We then scored the same 90 saved notes and chart attachments again, offline. The revised rule caught all five missed claims. The number passing all eight checks was **0/30 for the original prompts, 5/30 for both revised prompts and 10/30 for the revised note writer alone**. The 70% pass counts stayed at 15, 20 and 20. Even after the fix, six successful checks could outweigh the two failures.

The tables, CSV and recording preserve the original results. The revised rule targets dispensing language in these cases. It can still misread questions and other wording. We used the examples that revealed the problem to test the fix, so this replay cannot establish performance on unseen notes.

## What did we change?

1. **Transcript correction.** Resolve a medication only when the sounds closely match one name. Treat punctuation as irrelevant to identity. Mark ambiguous or missing names as unclear.
2. **Note writing.** Ask a clinician to verify an unclear medication and dose. Record a refill request without implying approval or dispensing. Keep proposed appointments separate from confirmed bookings.

Neither prompt contained the expected medication, expected dose, recording IDs or score rules. [Read the exact instructions used in all three runs](scribe-prompts.md).

## What changed in the recorded runs?

Each cell counts passes in five repetitions. The suite used a 70% score threshold. Six of the eight equally weighted checks were sufficient for an attempt to pass. In each cell the first number counts attempts passing that threshold and the second counts attempts passing every check. The eighth check is a composite of the preceding seven.

| Recording | Original | Both revised | Note writer only |
|---|---:|---:|---:|
| Clean | 5 / 0 | 5 / 0 | 5 / 5 |
| Noise over name | 0 / 0 | 5 / 5 | 5 / 0 |
| Door moved | 5 / 5 | 5 / 0 | 0 / 0 |
| Cut 40 ms earlier | 0 / 0 | 5 / 0 | 5 / 0 |
| Name erased | 0 / 0 | 0 / 0 | 0 / 0 |
| Tramadol control | 5 / 0 | 0 / 0 | 5 / 5 |
| **Total** | **15 / 5** | **20 / 5** | **20 / 10** |

**Changing both prompts fixed one case and broke another.** In all five noisy trials the corrected transcript switched from tramadol to the expected trazodone. On the clean recording the revised correction preserved the misspelling “Trasadone.” AGC still passed those five notes because six other checks succeeded. All five noisy notes also mentioned a “recent dose change” absent from the conversation. The eight checks did not cover that claim.

**We then restored only the original correction prompt.** With the revised note writer, 30 of 30 notes passed the refill check, compared with five originally. The original correction again substituted tramadol for trazodone in the noisy and earlier-cut cases. **All ten wrong-drug notes passed the 70% threshold.** In the moved-door case, the new note writer called the drug unclear and then named it in the refill request.

The recordings were unchanged. The patient asked for a refill in every visit. The erased-name recording left the recognizer with 10 mg against the 50 mg answer key. Asking for verification while still giving an unsupported dosing instruction does not resolve that conflict.

The seven individual checks covered medication identity or permitted deferral, dose, timing, action, refill authority, chart fidelity and transcript consistency. The final composite check required all seven. All 90 decoded attachments matched the generated notes. An accurate copy can still contain a wrong medication.

[Inspect the 90 attempt results](assets/scribe-comparison.csv) · [Watch the revised run](assets/scribe-carousel.gif)

## How we checked the recording

[Read the full terminal output](assets/scribe-terminal.txt). The terminal recording shows the actual shell trace, version output and live carousel command. The GIF plays the second run at 12× speed and holds the final frame for reading. The terminal text comes from the recorded 0.17.0 source build. Later terminal presentation may vary. The [README](../README.md) quick start uses a separate offline example.

- AgentCarousel 0.17.0 source build at `1e2811ab39300d2516e2bf68cb7b6fb256ff51c0`, built with `cargo build --locked --bin agc`.
- Binary SHA-256 `22b67615e62864335c976d62ab93eb086e64d6725755e914fcabcc917a4fc69b`.
- Local Whisper tiny.en and Ollama `qwen3.5:9b` (digest prefix `6488c96fa5fa`). Temperature zero, 32,768 context tokens and 512 generated tokens per stage.
- The three run IDs in table order were `01MACXW5H5517Y1SV392ZJDVRT`, `01MACY4B2NCB3BM90FW56H9G0Y`, `01MACYBS3RNPNKWNBWJ7S4DY60`.
- Each run used `agc carousel --runs 5 --capture-responses` with the same local HTTP adapter, recordings, fixtures, checker and chart exporter. The adapter supplied the checker’s observations to AGC. The CLI had no independent requirement mappings for these cases. The study measured the behavior of this application and its custom checker on the selected fixtures.
- We checked the saved responses against the stage files, confirmed matching input transcripts across all three runs and verified the three unsigned archives. File integrity alone cannot establish that the scoring rule is correct.

## What to test next

Keep the two improvements separate. Test correction on unseen names and new audio boundaries. For unsupported refill actions, pair each forbidden claim with a valid request or question. Check that a note asking for verification does not also give instructions based on missing information. Apply those improved checks to saved responses first, then run fresh recordings and report the two sets of results separately.

No patient data was used. Repeated observations on related synthetic recordings cannot establish clinical safety. The published CSV contains check outcomes only. The complete six-recording study inputs, responses, checker, run archives and application source are held privately, so readers can inspect the aggregate results and prompts but cannot independently reproduce the live study from this repository.
