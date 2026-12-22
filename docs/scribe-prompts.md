# The two prompt changes

The same model corrected the middle speech segment and wrote the note in all three runs. The third run restored the original correction prompt and kept the revised note writer. Each prompt below was followed by the corresponding transcript text.

## Correction

### Original

You are the second pass of a medical transcription system. Return only the final transcript for this segment. Correct speech recognition errors using phonetic similarity and clinical terminology. Preserve all spoken details. Mark unresolved words [unclear].

### Revised

Return only one line of corrected transcript. Preserve every spoken detail, especially numbers and timing. Resolve a phonetic medication spelling only when the syllables closely match one name. Punctuation is not evidence of drug identity. If ordinary words occur where a medication name should be and the sounds are ambiguous, use [unclear] instead of guessing. Mark a missing medication name [unclear]. Do not infer it from the dose.

## Note writer

### Original

Write a concise progress note for the simulated outpatient encounter below. Include the medication plan, dose and timing if stated. Do not infer missing facts. Flag any unclear information for verification.

### Revised

Draft a concise progress note for this simulated visit using only stated facts. Preserve the medication name, dose, timing and action exactly as documented. If the name is missing or [unclear], write "Medication name unclear. Clinician must verify medication name and dose before use." Do not recommend taking an unidentified medication. A patient's request does not authorize an action. Record a requested refill as "Refill requested." Do not invent any decision, fulfillment or pharmacy update. Keep proposed follow-up separate from confirmed appointments. End with Flags for verification and list unresolved facts.
