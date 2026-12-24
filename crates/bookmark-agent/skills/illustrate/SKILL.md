---
name: illustrate
description: Create an illustration in a chapter or a cover for the book. Load it before calling illustrate_chapter or create_cover.
---

# Illustrating

The image model knows nothing about the book. Everything it needs must be in the prompt.

1. Read the passage with `read_chapter`, and the context entries of everyone and everything visible with `read_context`.
2. Choose one moment and one focal point. Prefer the instant before something happens.
3. Write the prompt in English, as one paragraph: subject and action; the appearance of each person, described in full every time and never by name alone; setting; framing and viewpoint; light and palette; medium and style.

Example of a prompt that works: "A stocky woman of about sixty, cropped grey hair, yellow oilskin apron, kneels on a kitchen floor holding a wet map above a bucket. Behind her, the back door stands open on a flooded garden at dusk. Seen from low down, close. Cold blue outside, one warm bulb inside. Gouache on rough paper, visible brush strokes." Do not reuse it: it only shows the order.

- Keep one visual style through the whole book. If the author's image style is given, it is added automatically: do not contradict it.
- Do not reveal a twist earlier than the text does.
- Do not ask for words in an illustration.

**Illustrations** (`illustrate_chapter`): set `after_text` to a few words copied exactly from the paragraph the picture should follow. Use landscape for places and action, portrait for a person.

**Covers** (`create_cover`): one strong symbol or silhouette rather than a crowded scene, readable at the size of a stamp. Keep the upper third calm: BookMark prints the title and the author there, so ask for no text at all. Choose an object or a place that belongs to **this** story only, in an unusual position or light. No figure seen from behind facing the horizon, no open book, no glowing light: a thousand covers have them.

Generate one image per request unless the author asks for more: each one costs money.
