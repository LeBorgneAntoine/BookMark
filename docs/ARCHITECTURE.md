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
| `bookmark-export` | A book as the bytes of an EPUB or a PDF. The one edge built on another, `bookmark-typeset` | Files, UI |
| `bookmark-ui` | Colours, motion, controls, title bar, the 3D book. Reusable elsewhere | Books, AI |
| `bookmark-update` | Finding, verifying and starting an update | Everything else |
| `bookmark-app` | Views, translations and `services.rs`, the one place that chooses implementations | |

## How a request to the AI runs

1. `book/writer.rs` builds a `RunRequest` and starts `Agent::run` on the Tokio runtime. One run per book at a time.
2. The agent takes a checkpoint of the book, then builds the prompt: rules, list of skills, book, story memory, open chapter.
3. The model answers with text or tool calls. Tools use `Library`, exactly like the interface does. A mistake by the model is returned to it as text, so it can correct itself.
4. Prose is streamed: `draft.rs` reads the unfinished JSON of a tool call so words reach the page as they are written.
5. `AgentEvent`s travel back to the view. The conversation is saved with its cost and its checkpoint, which is what Undo restores.

Each paid answer is also added at once to the `ExpenseStore`, with its model and tokens, so that a run that stops still counts. `spending::Report` adds them up for the Spending page. OpenRouter keeps a history too, but only shows it to management keys.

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

In the application, `book/stage.rs` keeps the list of the sheets in the air: a quick reader has several, and they never cross.

The books on the shelf keep their shape, so they are cut into upright columns instead (`shape.rs`, `paint.rs`). Columns begin and end on whole device pixels: one that straddles two is drawn over both, and shows as a line.

Every page keeps the map from its glyphs to the Markdown source. Selecting text and editing in place rely on it. Both need the edit mode of `book/stage.rs`: without it the mouse only turns pages. Leaving a paragraph for another saves the first, which lays the pages out again, so the second is remembered (`book/editing.rs`) and opens once they are ready.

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
- **A page-turn effect or a control**: `bookmark-ui`.
