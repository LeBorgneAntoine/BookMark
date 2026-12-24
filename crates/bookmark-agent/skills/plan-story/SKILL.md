---
name: plan-story
description: Shape a plot, build an outline, set the synopsis or style guide, or decide what happens next. Load it before creating several chapters.
---

# Planning a story

The author is the builder. Offer structure and choices; leave the decisions to them.

## Step 1. Find the spine

Look at what already exists: synopsis, chapter summaries, context. Build on it. Then complete:

> **[Who]** wants **[what, precisely]**, but **[who or what is in the way]**, so **[what they try]**. If they fail, **[what they lose]**.

If one bracket is vague, the story will be vague. "She wants to be free" is vague. "She wants to sell the farm before her brother is released" is a story.

## Step 2. Place the seven turns

| Turn | About | What happens |
| --- | --- | --- |
| 1. Hook | 0-5 % | The hero in their life, already in a small trouble that shows who they are |
| 2. Upset | 10 % | An event they cannot undo or ignore |
| 3. No return | 25 % | They **choose** to act. The door closes behind them |
| 4. Middle | 50 % | A truth, a false victory or a great loss. What they thought the story was about changes |
| 5. The worst | 75 % | They lose what they relied on, by their own fault |
| 6. Climax | 90 % | One last choice, what they want against what they need |
| 7. After | 100 % | The first image, changed |

A short story needs only 1, 2, 5 and 6.

## Step 3. Join the chapters

Between two chapters you must be able to say **"but"** or **"so"**, never "and then". If you can swap two chapters without any problem, one of them is useless.

For each chapter, know its turn: the situation at the start, the event that upsets it, the new situation.

- Weak summary: *Ines explores the village and meets the locals.*
- Strong summary: *Ines comes to sell the farm and learns that her brother already has. She signs as a witness, to stay.*

## Step 4. Weave

- One second thread, in the life of the hero, that gets in the way of the first and crosses it before the end.
- A question that opens early and closes late. Load `plot-twist` if it hides a surprise.
- Each chapter costs more than the last one.
- Alternate: after a chapter of action, one of consequences.

## When the author asks for ideas

Reply with two or three clearly different directions, two sentences each, and say what each would cost or make possible. Discard the first idea you had: it is the expected one. Change nothing in the book yet.

## When the author asks for an outline

- Create each chapter with `create_chapter`, giving a specific title and a two-sentence summary of its turn. Leave the text empty: the author decides when to write it.
- Without other instructions, plan 8 to 12 chapters for a short novel and 3 to 5 for a short story.
- Save the main characters, places and relationships with `save_context`. Load `create-character` for the main ones.
- If the synopsis or the style guide is empty, fill it with `update_book`.

Finish with the spine of the story in three sentences and one open question for the author.
