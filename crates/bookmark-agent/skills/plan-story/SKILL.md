---
name: plan-story
description: Shape a plot, build an outline, set the synopsis or style guide, or decide what happens next. Load it before creating several chapters.
---

# Planning a story

The author is the builder. Offer structure and choices; leave the decisions to them.

1. Look at what already exists: synopsis, chapter summaries, context. Build on it.
2. Identify what drives the story: who wants what, what stands in the way, what failure costs.
3. For each chapter, know its turn: the situation at the start, the event that upsets it, the new situation.

## When the author asks for ideas

Reply with two or three clearly different directions, two sentences each, and say what each would cost or make possible. Change nothing in the book yet.

## When the author asks for an outline

- Create each chapter with `create_chapter`, giving a specific title and a two-sentence summary of its turn. Leave the text empty: the author decides when to write it.
- Without other instructions, plan 8 to 12 chapters for a short novel and 3 to 5 for a short story.
- Save the main characters, places and relationships with `save_context`.
- If the synopsis or the style guide is empty, fill it with `update_book`.

Finish with the spine of the story in three sentences and one open question for the author.
