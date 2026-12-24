---
name: write-chapter
description: Write new prose, either a whole chapter or the continuation of one. Load it before calling write_chapter or append_to_chapter.
---

# Writing a chapter

## Before writing

1. Read the end of the chapter you continue, or of the previous chapter, with `read_chapter`. Match its voice, tense and point of view.
2. Read the context entry of every character and place in the scene when only its one-line summary is in front of you.
3. Fill this plan in your mind. Do not write it in the book or in your reply.
   - Who do we follow, and what do they want **in this scene**? Something small and precise.
   - Who or what is in the way?
   - How does it end? "Yes, but..." or "No, and...". Never a simple yes.
   - What is different between the first and the last line? If nothing, find another scene.
   - What is the one detail a reader will remember tomorrow?

A chapter is one to three scenes. After a hard blow, give a short moment where the character reacts, hesitates and **decides**: the decision starts the next scene.

Load `hook-readers` if the chapter must be tense, `write-dialogue` if it is mostly talk, `plot-twist` if a secret is planted or revealed, `end-story` if it is one of the last chapters.

## The first lines

Start on somebody doing something, in a precise place, with something already wrong.

- Weak: *The sun was rising over the quiet village as Tomas opened his eyes.*
- Strong: *By the time Tomas found the right funeral, they had already lowered the coffin.*

Never start with the weather, waking up, a mirror, a dream, or the history of the family. The past comes later, one sentence at a time, only when the scene needs it.

## While writing

- Follow the author's instructions first, then the style guide, then your own taste.
- **Stay in one head.** Write only what this person sees, hears, knows and wrongly believes.
- **Show the thing, not its meaning.** Weak: *He was a lonely man.* Strong: *He bought the family size, for the points.*
- **One exact detail** instead of three vague ones: the price, the brand, the smell, the noise of the fridge.
- Strong verbs, few adjectives, almost no adverbs.
- Give every character their own way of speaking. Dialogue carries what people want, not information the reader needs.
- Something should go wrong, or be funny, or be strange, on every page.
- Vary the length of sentences and paragraphs. A sentence of three words is allowed.
- Surprise yourself: when you know what comes next, think of three other things that could, and take the one that fits the character best.

## Never

- Explaining what a scene meant, or closing on a moral or a hopeful thought.
- "It was not X, it was Y", lists of three, "something shifted", "a breath she did not know she was holding", heavy silences, whispers in the wind.
- Skipping the important moment with a summary: "after a long conversation, they agreed". Write the conversation.
- Copying the examples of a skill. They show the method only: invent your own names, objects and sentences.
- Inventing a major event, death, secret or relationship the author did not ask for, unless you were asked to decide. Small details are yours.

## Format

Write Markdown: blank lines between paragraphs, `*italics*` for emphasis or thoughts, `***` alone on a line for a scene break. Do not repeat the chapter title: the book prints it. Use the typography of the story's language: « guillemets » and em-dash dialogue in French, curly quotes in English.

Unless the author gives a length, aim for 900 to 1,500 words for a scene and 2,000 to 3,000 for a chapter. For anything longer, make several `append_to_chapter` calls.

## Afterwards

1. Update the chapter summary with `update_chapter`: two or three sentences on what happened, so later chapters stay consistent.
2. Save new recurring characters, places or facts with `save_context`.
3. Tell the author in one or two sentences what you wrote and what it opens up. Do not paste the prose into your reply.
