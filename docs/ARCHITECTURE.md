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
| `bookmark-core` | The model (`Book`, `Chapter`, `ContextEntry`, `Settings`), the use cases (`Library`) and the ports they need | Files, network, UI |
| `bookmark-storage` | `BookStore`, `SettingsStore` and `SecretStore` on Windows | AI, UI |
| `bookmark-openrouter` | `TextModel` and `ImageModel` over HTTP | Books, UI |
| `bookmark-agent` | The loop between a model and its tools, the skills, the prompts | OpenRouter, files, UI |
| `bookmark-typeset` | Markdown to paginated, hyphenated page images | Books, UI |
| `bookmark-ui` | Colours, motion, controls, title bar, the 3D book. Reusable elsewhere | Books, AI |
| `bookmark-update` | Finding, verifying and starting an update | Everything else |
| `bookmark-app` | Views, translations and `services.rs`, the one place that chooses implementations | |

## How a request to the AI runs

1. `book/writer.rs` builds a `RunRequest` and starts `Agent::run` on the Tokio runtime. One run per book at a time.
2. The agent takes a checkpoint of the book, then builds the prompt: rules, list of skills, book, story memory, open chapter.
3. The model answers with text or tool calls. Tools use `Library`, exactly like the interface does. A mistake by the model is returned to it as text, so it can correct itself.
4. Prose is streamed: `draft.rs` reads the unfinished JSON of a tool call so words reach the page as they are written.
5. `AgentEvent`s travel back to the view. The conversation is saved with its cost and its checkpoint, which is what Undo restores.

Leaving a book does not stop its run.

## How a page is drawn

`bookmark-typeset` works on its own thread (`press.rs`). It breaks paragraphs, paginates chapters and draws each page to an image. `book/layout.rs` assembles chapters into spreads. `bookmark-ui`'s `book::curl` computes the shape of a turning leaf as narrow vertical columns, and `book::paint` draws page images through them, then the shading. The same engine draws the books on the shelf.

Every page keeps the map from its glyphs to the Markdown source. Selecting text and editing in place rely on it.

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
%APPDATA%\BookMark\   settings, session, logs
```

Files are written to a temporary file and then renamed, so a crash leaves the old version or the new one. Deleted books go to `Books\.trash`.

## Where to add things

- **A setting**: a field with a default in `core/settings.rs`, a row in `app/settings/`. Older files load without it.
- **A language**: a file in `app/locales/`, its entry in `i18n.rs`. A test compares its keys and placeholders with the others.
- **A tool for the AI**: a definition in `agent/tools/`, listed in `tools.rs`, and a label in the locales under `action`.
- **A built-in skill**: a folder in `agent/skills/`. See [Writing skills](SKILLS.md).
- **Another AI provider**: implement `TextModel` or `ImageModel`, choose it in `services.rs`.
- **A kind of story memory**: a variant of `ContextKind`, an icon and its labels.
- **A page-turn effect or a control**: `bookmark-ui`.
