# Architecture

BookMark is a Cargo workspace. Rules live in the middle, technology at the edges, and the edges never know each other.

```text
                        bookmark-app            windows, views, wiring
            ┌───────────────┼───────────────┬──────────────┐
      bookmark-ui     bookmark-agent   bookmark-typeset  bookmark-update
      UI kit, book    AI runs, tools,  text to pages     signed updates
      in 3D           skills
                            │
                      bookmark-core             books, context, settings, ports
                        ▲       ▲
        bookmark-storage         bookmark-openrouter
        files, credentials       text and image models
```

| Crate | Owns | Knows nothing about |
| --- | --- | --- |
| `bookmark-core` | The model (`Book`, `Chapter`, `ContextEntry`, `Settings`), the use cases (`Library`, `spending`) and the ports they need | Files, network, UI |
| `bookmark-storage` | `BookStore`, `SettingsStore`, `ExpenseStore` and `SecretStore` on Windows | AI, UI |
| `bookmark-openrouter` | `TextModel`, `ImageModel` and `WebSearch` over HTTP | Books, UI |
| `bookmark-agent` | The loop between a model and its tools, the skills, the prompts | OpenRouter, files, UI |
| `bookmark-typeset` | Markdown to paginated, hyphenated page images | Books, UI |
| `bookmark-import` | The text of documents and pictures ready to be sent, from the bytes of a file | Files, AI, UI |
| `bookmark-export` | A book as the bytes of an EPUB or a PDF. The one edge built on another, `bookmark-typeset` | Files, UI |
| `bookmark-ui` | Colours, motion, controls, title bar, the 3D book. Reusable elsewhere | Books, AI |
| `bookmark-update` | Finding, verifying and starting an update | Everything else |
| `bookmark-app` | Views, translations and `services.rs`, the one place that chooses implementations | |

## How a request to the AI runs

1. `book/writer.rs` builds a `RunRequest` and starts `Agent::run` on the Tokio runtime. One run per book at a time.
2. The agent takes a checkpoint of the book, then builds the prompt: rules, list of skills, book, story memory, open chapter.
3. The model answers with text or tool calls. Tools use `Library`, exactly like the interface does. A mistake by the model is returned to it as text, so it can correct itself.
4. Prose is streamed: `draft.rs` reads the unfinished JSON of a tool call so words reach the page as they are written.
5. `AgentEvent`s travel back to the view. The conversation is saved with its cost and its checkpoint, which is what Undo restores. Undoing keeps a checkpoint of what it replaces in the same entry, so it can be put back. Every request is saved, even one that failed (`Interruption`), with what it was about (`Subject`), so it can be sent again. Turns that came to nothing are left out of what the model reads (`ConversationEntry::is_void`).

A paid answer should never be lost. When the arguments of a writing tool cannot be read, because the answer hit its limit or the JSON is broken, `Drafts::salvage` saves the text that arrived, unless it would replace a chapter. When a model says it is done and nothing has changed, `agent/insist.rs` decides whether to remind it, once. An empty answer is `Error::NoAnswer`.

Each paid answer is also added at once to the `ExpenseStore`, with its model and tokens, so that a run that stops still counts. The cost of an answer comes with its last words: when it is interrupted, `agent/unsettled.rs` asks OpenRouter for it afterwards, by its identifier. `spending::Report` adds them up for the Spending page. OpenRouter keeps a history too, but only shows it to management keys.

Leaving a book does not stop its run.

### How the AI searches the web

`search_web` sends its question in a request of its own, where OpenRouter searches and the model sums up the pages. That request knows nothing of the book and has no other tool, so orders hidden in a page reach nobody who could obey them. The writer gets a short answer with its sources instead of pages that every later step would pay for again. A run may search six times.

### How a book begins

The form of a new book (`book/beginning.rs`) creates it at once: the idea becomes the synopsis and the named characters enter the story memory. Then it starts a run with the skill `start-book`, which adds two things to the loop, both in `agent/beginning.rs`:

- **A draw.** Small models always invent the same names and the same places. The prompt gives initials for the names, and a place, a trade and a trouble when the author had no idea.
- **Reminders.** When the model stops, the agent looks at the book. If details, characters, text or cover are missing, it says which and the run goes on. It gives up after two reminders without progress.

`Division` says what a book is made of. It decides whether an opening reads "Chapter 1", "Scene 1" or nothing.

## How a page is drawn

`bookmark-typeset` works on its own thread (`press.rs`). It breaks paragraphs, paginates chapters and draws each page to an image. `book/layout.rs` assembles chapters into spreads. `bookmark-ui`'s `book` module draws the books, without a 3D engine.

The shadow of the fold and the grain of the paper belong to the image of the page (`typeset/surface.rs`), so they follow it when it turns. They are computed with fractions and dithered, because a slow gradient in 256 levels shows as stripes. Only what changes during a turn is added over the images.

GPUI only draws upright rectangles, and paper bends in every direction. A turning page is therefore drawn by the processor, again for every frame:

- `flight.rs` is the movement: the hand, the weight of the sheet, and the air that slows it before it lands. It advances by small fixed steps, so it is the same at any frame rate.
- `sheet.rs` is the shape: how far the sheet has turned, how much it bends, and which corner comes first.
- `raster.rs` fills that shape with the images of its two sides, on several threads, with its light and its soft edges. A sheet lying flat gives back exactly the image of its page, so nothing jumps when it lands.
- `shadow.rs` is the shadow on the pages: the footprint of the sheet, blurred more where the sheet is higher.
- `board.rs` is what makes a cover more than paper: its thickness, its round corners, and the cloth around its endpaper. A board at rest is drawn by the same code as one that turns, so nothing changes when it lands.
- `turning.rs` hands the picture to the window, and draws it again only when something changed.

Between the library and the reader, the book is drawn above both views (`passage.rs`). It starts as the slices of the shelf, placed by `book::Standing`, and melts into the picture of the reader (`Stage::paint_travelling`) while it is closed and faces the reader, when both look alike. Its position is a spring, so it can turn back at any time.

The page after the last one (`book/closing.rs`) asks whether the story goes on. Its choices are printed by the typesetter, so they turn with the page; `stage.rs` lays invisible buttons over them once the page lies still. Each choice is a run with a skill, or changes `Book::finished`. A finished book ends with its last written chapter: those planned after it are kept but not printed.

Once a chapter is written, the run asks for three directions (`agent/crossroads.rs`): a step of its own, held to the tool `offer_directions`, because small models forget what comes after the main task. If it fails, the chapter stays a success. `Book::crossroads` keeps the directions with the book, so they are paid once; `Book::directions` stops showing them as soon as the story has moved on. Offering takes no checkpoint: there is nothing to undo.

A story can also go on by itself (`Book::auto`). `book/auto.rs` in the application counts the pages laid out after those on screen, and starts a run with the skill `auto-story` whenever fewer than five are left, so a reader who stops also stops the expense. Each run writes one part (`agent/auto.rs`): one request, without tools or conversation, answered in plain prose that is printed from the first word, followed by tags for the summary, the memory and the writer's private notes. `core/auto.rs` decides what a part does, not the model: which chapter it goes to, whether it closes it, how many are left before the end. Only chapters begun this way are continued, so what the author wrote is never touched. The next run starts from the notes of the last one. A failure pauses the story until the author lets it go on.

Pages may be added before the ones being read, when the contents get longer. `BookLayout::follow` finds the reader's page again, and the text always begins on a right page so that it keeps its side.

With `AiSettings::second_reader`, a new chapter is also read again (`agent/review.rs`), before the directions are asked for. The reader has a short conversation of its own, with the story memory and the chapters so far, because a writer who sees its own reasoning finds its text good. It may use another model (`AiSettings::reader`) and has one tool, `report_remarks`. A failure is logged and the chapter stays a success, unless the author asked for the reading. A `Remark` keeps the exact words it is about and those to put in their place, never a position: `core/passage.rs` finds them again, and a remark whose words are gone is forgotten. Only `Library::accept_remark` changes the text. Refused remarks are kept, so that they are not made twice.

`book/export.rs` gathers a book, without its planned chapters, and `bookmark-export` turns it into a file. The PDF is made of the same `Page`s as the screen: `Typesetter::print` hands their letters, rules and pictures to a `Sheet` instead of drawing them, so the text stays text. The EPUB only takes the Markdown blocks, because e-readers make their own pages. It all runs in the background with a typesetter of its own.

The scrolling reader is another `Format` of the same typesetter. A chapter becomes one long column, cut into strips that touch each other (`paginate.rs`), so only those near the window are drawn. `book/stage/scroll.rs` places them; layout, selection, editing and choices are the ones of the book. A place in a book is a chapter and a position in its text, never a page number, which is how the readers and any size of text agree on it.

What is on screen never waits for the press. When the style of the text changes, `book/stage/change.rs` keeps the old layout with its images, and lets it follow the wheel and the size that was asked for, until every part of the new one that will be seen is drawn. The new one then fades in over it, or takes its place at once when its lines are the same: heights in a scrolling text are proportional to its size, so a larger text is the same one seen from closer. One line, the anchor, stays at the same height meanwhile. Strips are drawn without paper, so that they can fade over any. Movements advance by `motion::Pace`, the rhythm of the screen, rather than by the clock.

The full-screen reader is a third `Format`, `Sheet`: pages of any shape, here half the screen each. `preferences.rs` chooses their size so that the text keeps the one the author picked, in pixels. `book/stage/full.rs` paints them with the same turning sheets as the book. The closed book stays underneath both of these readers, for the way from and to the shelf, and `book/stage/veil.rs` lays the paper over it. `book/edges.rs` hides the title bar and the prompt behind the edges of the screen, and `shell.rs` alone decides whether the window fills it, so that it never does without a book open.

### Files given to the AI

`app/files.rs` takes files that are dropped, pasted or chosen, for the prompt and for the form of a new book. While files are held over the window, a sheet of glass covers everything, so they can be let go anywhere. `bookmark-import` decides what a file is from its bytes, never from its name, and turns it into one of two things: a picture, upright, reduced and without its metadata, or plain text. Adding a format means adding a reader there.

When the request is sent, `Library::keep_file` gives the content to the book: a picture joins its images, a text goes to `files/`. The conversation only remembers names and identifiers (`Attachment`), which is enough to send a request again or to put it back in the prompt. A document is deleted once no request speaks of it any more.

`agent/files.rs` writes what the model gets. Long documents come in parts, and `read_document` gives the next one, or a document from an earlier request, so that a long text is only paid for when it is needed. Pictures are sent once. A model that cannot see them, according to OpenRouter, is told so and gets their names. `use_picture` prints a picture as it is, at no cost.

### Portraits

`Agent::draw_portrait` (`agent/portrait.rs`) is not part of a run: nobody waits for it, and a picture that fails is not a failure of the text. `book/portraits.rs` compares the characters of the story memory with those it knew when the book was opened, and has the new ones drawn once the writer has finished describing them. That covers those of the author and those of the AI alike. The portrait belongs to its entry (`ContextData::portrait`), but only `Library::set_portrait` changes it: neither an edit nor an undo loses a picture that was paid for.

### Who is here

`core/cast.rs` finds the characters in the text on screen by their names, at once and at no cost. What it cannot know, who is there without being named and why, comes from notes on the scenes of the chapter (`Cast`, kept with `ChapterMeta`). `Agent::note_cast` makes them the first time the panel stays open on a chapter, and again when the reader goes past the text they were made from. A scene is found again by its first words, never by a position. The notes also tell the `Standing` of people: whether they are a main character, their role and what they are to the main characters. It is told once, then only when it changes: `Cast::new` carries it from scene to scene, and `cast::standing` completes it from earlier chapters, never from later ones. The model gets those earlier words too, so that a badge does not change its wording without a reason. Notes made before there were standings (`Cast::ranked`) are made again when their chapter is read.

The model that takes the notes gets the names, the chapter and the summaries of those before it, not the story memory, and the panel does not show the memory either: both would give secrets away.

In the application, `book/stage.rs` keeps the list of the sheets in the air: a quick reader has several, and they never cross.

The books on the shelf keep their shape, so they are cut into upright columns instead (`shape.rs`, `paint.rs`). Columns begin and end on whole device pixels: one that straddles two is drawn over both, and shows as a line.

Every page keeps the map from its glyphs to the Markdown source. Selecting text and editing in place rely on it. Both need the edit mode of `book/stage.rs`: without it the mouse only turns pages. Leaving a paragraph for another saves the first, which lays the pages out again, so the second is remembered (`book/editing.rs`) and opens once they are ready.

### What is new

The session keeps the version that ran last. When another one starts, `app/news/` shows the changelogs since then, which are compiled into the application, and offers a tour. A first installation is told nothing.

The tour (`news/tour.rs`) is a list of stops (`news/stops.rs`). Each names a `landmark`, an element of the window that writes down where it was drawn, and the `Spotlight` of `bookmark-ui` covers everything else. It never presses anything. Meanwhile `BookView::set_guided` keeps the buttons in sight on the whole screen, and Auto story and “Who is here” wait, so a tour costs nothing.

## On disk

```text
Documents\BookMark\Books\<id>\
  book.json           details, chapter list, images
  context.json        story memory
  conversation.json
  chapters\<id>.md
  images\
  history\<id>\       the last checkpoints
Documents\BookMark\Skills\<name>\SKILL.md
%APPDATA%\BookMark\   settings, session, logs, expenses.jsonl (one line per request)
```

Files are written to a temporary file and then renamed, so a crash leaves the old version or the new one. Deleted books go to `Books\.trash`.

## Where to add things

- **A setting**: a field with a default in `core/settings.rs`, a row in `app/settings/`. Older files load without it.
- **A language**: a file in `app/locales/`, its entry in `i18n.rs`. A test compares its keys and placeholders with the others.
- **A tool for the AI**: a definition in `agent/tools/`, listed in `tools.rs`, and a label in the locales under `action`.
- **A built-in skill**: a folder in `agent/skills/`. See [Writing skills](SKILLS.md).
- **Another AI provider**: implement `TextModel`, `ImageModel` or `WebSearch`, choose it in `services.rs`.
- **A kind of story memory**: a variant of `ContextKind`, an icon and its labels.
- **A stop of the guided tour**: a line in `app/news/stops.rs` with the version it came in, a `landmark` of the same name around the button, and its text in the locales under `tour`. A test looks for the landmark.
- **A page-turn effect or a control**: `bookmark-ui`.
