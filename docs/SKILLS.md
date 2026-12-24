# Writing skills

A skill teaches the AI how to do one kind of task. The AI sees the name and description of every skill, and loads the full text when a request calls for it. You can also pick one next to the prompt.

Put yours in `Documents\BookMark\Skills`, one folder per skill, then choose **Refresh** in **Settings › Skills**:

```text
Skills\
  noir-voice\
    SKILL.md
```

```markdown
---
name: noir-voice
description: Write or restyle scenes in the voice of a 1940s crime novel. Load it before writing any chapter of a detective story.
---

# A noir voice

- First person, past tense. Short sentences, dry similes, at most one per paragraph.
- The city is a character: name streets, weather and neon.
- Never explain a feeling. Show what the narrator does instead.
```

- `name` matches the folder: lowercase letters, digits and hyphens.
- `description` says what the skill does **and when to load it**. The AI decides from this line alone.
- A skill with the name of a built-in one replaces it.

## Writing for small models

Cheap models follow a recipe better than advice. The built-in skills keep to these rules:

- **Steps in order**, each with one thing to do and one thing to produce.
- **An example of each**, a weak one next to a better one. Vary them: a small model copies names and places from your examples.
- **Something to count or check** ("at most one simile per page") rather than a quality ("elegant").
- **Under 1,000 words.** Put the rest in another skill and name it.

Skills can refer to the AI's tools by name: `read_chapter`, `write_chapter`, `append_to_chapter`, `replace_passage`, `save_context`, `illustrate_chapter`, `create_cover` and others. The built-in skills in [`crates/bookmark-agent/skills`](../crates/bookmark-agent/skills) are good examples.
