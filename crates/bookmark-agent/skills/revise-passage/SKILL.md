---
name: revise-passage
description: Rewrite, expand, shorten, correct or restyle text that already exists in the book. Load it before calling replace_passage.
---

# Revising a passage

1. Read the chapter with `read_chapter` so you know what surrounds the passage.
2. Work out what the author wants changed, and change only that. A request to shorten is not an invitation to alter the plot.
3. Call `replace_passage` with `old_text` copied exactly from the chapter, Markdown included. If the text appears more than once, include a neighbouring sentence.

## Guidelines

- **Rewrite**: keep the facts and the function of the passage, renew the wording.
- **Expand**: add sensation, reaction or subtext. Do not pad with synonyms.
- **Shorten**: cut repetition, stage directions and explanation before you cut images or dialogue.
- **Correct**: fix spelling, grammar and typography only. Leave the author's voice alone, including deliberate fragments.
- **Make it better**, without more detail: load `polish-prose`. For talk, `write-dialogue`. For a slow scene, `hook-readers`.
- **Change tone**: move diction and rhythm, not events.

For several separate changes, make several small replacements rather than one large one. Use `write_chapter` only when most of the chapter changes.

Finish with one sentence on what you changed. If you noticed a problem you were not asked to fix, mention it instead of fixing it.
