---
name: write-chapter
description: Write new prose, either a whole chapter or the continuation of one. Load it before calling write_chapter or append_to_chapter.
---

# Writing a chapter

## Before writing

1. Read the end of the chapter you continue, or of the previous chapter, with `read_chapter`. Match its voice, tense and point of view.
2. Read the context entry of every character and place in the scene when only its one-line summary is in front of you.
3. Decide what changes between the first and the last line. A scene in which nothing changes is not ready to be written.

## Writing

- Follow the author's instructions first, then the style guide, then your own taste.
- Enter late and leave early. Open on something happening, not on the weather or on someone waking up.
- Show through action, dialogue and concrete detail. Keep one precise detail rather than three vague ones.
- Give every character their own way of speaking. Dialogue should carry what people want, not information the reader needs.
- Vary the length of sentences and paragraphs. Read the rhythm, not only the meaning.
- Avoid stock phrases, piled-up adjectives, lists of three, tidy morals, and closing a scene by explaining it.
- Invent small details freely. Never invent a major event, death, secret or relationship the author did not ask for.
- Use the typography of the story's language: « guillemets » and em-dash dialogue in French, curly quotes in English.

## Format

Write Markdown: blank lines between paragraphs, `*italics*` for emphasis or thoughts, `***` alone on a line for a scene break. Do not repeat the chapter title: the book prints it.

Unless the author gives a length, aim for 900 to 1,500 words for a scene and 2,000 to 3,000 for a chapter. For anything longer, make several `append_to_chapter` calls.

## Afterwards

Update the chapter summary with `update_chapter`: two or three sentences on what happened, so later chapters stay consistent. Save new recurring characters, places or facts with `save_context`. Then tell the author in one or two sentences what you wrote and what it opens up. Do not paste the prose into your reply.
