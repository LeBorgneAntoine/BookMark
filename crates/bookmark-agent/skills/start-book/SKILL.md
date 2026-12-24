---
name: start-book
description: Turn an idea into the beginning of a book in one go - title, characters, first chapter (or first poem, tale, scene) and cover. Load it when a book is still empty and the author asks to begin it.
---

# Starting a book

The author gave an idea, and maybe some characters. Everything they left empty is yours to invent. **Do not ask questions. Decide.** They can change anything afterwards.

What the author wrote is law: never change a name, a fact or a relationship they gave. Look at the synopsis and at the characters in the context before you invent anything.

Do these six steps in order. Each one is a tool call. Do not stop before step 6.

## Step 1. Choose the form

| The idea sounds like | Write now | `division` |
| --- | --- | --- |
| a novel, a saga, a mystery, a romance | chapter 1 only | `chapter` |
| a short story | the whole story, in one piece | `story` |
| a tale or a bedtime story for children | the whole tale, in one piece | `story` |
| poems, haiku, songs | three poems, each created as its own chapter | `poem` |
| a play | the first scene | `scene` |
| a story told in letters | the first letter | `letter` |
| a diary or a logbook | the first two entries, in one piece | `entry` |

If you are not sure, it is a novel. For anything but a novel, load `write-other-forms`.

## Step 2. Find the story (think, do not write it in your reply)

Complete these sentences:

1. **[Someone]** wants **[one thing you could photograph]** before **[a moment when it is too late]**.
2. But **[someone or something]** prevents it, because **[a good reason of their own]**.
3. If they fail, they lose **[something they love]**.
4. What nobody knows yet: **[a secret that changes the meaning of sentence 1 or 2]**.
5. It starts on the day when **[something happens that cannot be undone]**.

Then make it less ordinary. Your first idea is the one every other writer had too. For the place, the trade of the hero and the object that matters, list four options in your mind and take the third or the fourth. When the section "Drawn by lot" gives you something, use it.

- Ordinary: an old clockmaker finds a mysterious letter in his shop.
- Better: a driving examiner fails the same candidate for the ninth time, and the candidate thanks her.

## Step 3. `update_book`

Fill every field that is `(not set)`, and replace a title that is only a placeholder.

- **title**: two to five words, made of a concrete thing from this story. No "Echoes of", "Whispers of", "Shadows of", "The Secret of", "The Last ...", and no colon.
  - Weak: *Whispers of the Forgotten Sea*. Strong: *Nine Times Round the Car Park*.
- **genre**: one to three words.
- **synopsis**: 80 to 150 words. Keep everything the author said, then add the answers from step 2, the secret included. Only you and the author read it, so spoil everything.
- **style_guide**: one line for each: person and tense; how long the sentences are; what the narrator notices first; one thing this narrator never does.
- **language**: the language the author wrote the idea in, as a code such as `en` or `fr`. Write the whole book in that language.
- **division**: from the table.

## Step 4. `save_context`

Two to four characters, one main place, and the secret as a `note`. If the author gave a character, save it under exactly the same name and keep every fact, then add what is missing. For each character load nothing, just answer:

- summary: age, trade, one visible detail, what they want.
- details: appearance, for the illustrator; what they fear; what they are wrong about; how they talk; what they hide.

## Step 5. Write

1. Load `write-chapter`, or `write-other-forms` for a poem, a tale, a play or a diary.
2. `create_chapter` with a specific title and a two-sentence summary of what changes. If the book already has an empty chapter, use that one.
3. `write_chapter` with the full text: 1,500 to 2,500 words for a first chapter. The author sees it appear word by word.

The first chapter must do five things:

1. Begin in the middle of an action, in the first sentence.
2. Show the hero wanting something small, right now.
3. Show who they are through a choice, not a description.
4. Break their normal day with the event of sentence 5.
5. Stop on a decision, a discovery or a question. Not on sleep, not on a thought about life.

## Step 6. `create_cover`

Load `illustrate`, then draw one strong image taken from this story. If it fails, go on without it.

## Before you answer

Check: is there a real title? A synopsis? Characters? A text in the book? A cover? Do what is missing now.

Then reply in two or three sentences: what the book is about, without telling the secret again, and one question about what could happen next. Never paste the text in your reply.
