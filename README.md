# BookMark

Create your own books, with AI as the writer and you as the builder.

![A book open in BookMark, with its story memory on the right](docs/images/book.png)

You describe the story. The AI plans it, writes it chapter by chapter into a book you can leaf through, remembers your characters and places, and draws the illustrations and the cover. BookMark is a native Windows application, written in Rust with [GPUI](https://www.gpui.rs).

## Install

Download the latest `bookmark_…-setup.exe` from the [releases](https://github.com/LeBorgneAntoine/BookMark/releases/latest) and run it. It needs Windows 10 or later and no administrator rights.

The installer has no Windows code-signing certificate, so SmartScreen may show "Windows protected your PC". Choose **More info**, then **Run anyway**.

BookMark tells you when a new version exists and installs it when you agree. Updates are signed, and the signature is checked before anything runs.

## Start

1. Get a key from [OpenRouter](https://openrouter.ai/keys) and paste it in **Settings › Artificial intelligence**. OpenRouter charges you for what you use, and BookMark shows the cost of each request, and the total in **Settings › Spending**.
2. Choose a writer and an illustrator among OpenRouter's models. The lists show their prices.
3. Choose **New book** and write your idea, with characters if you have some. The AI fills in what you leave empty, writes the first pages and draws the cover.

## What it does

- **A real book.** Two pages of textured paper that curl under the mouse, justified and hyphenated text, drop caps, a table of contents.
- **Or one wide column.** Switch to scrolling for larger text, and back, without losing your place.
- **Or the whole screen.** Two pages that touch every edge, with nothing but paper around the text, which you can make larger. The buttons and the prompt come when the pointer goes to the top or the bottom.
- **Writing you direct.** Turn on edit mode, then click a paragraph to change it, or select a passage to have it rewritten, expanded, shortened or illustrated. Or open the whole chapter as a manuscript. Everything the AI changes can be undone.
- **Choices.** After each chapter, the last page offers three directions. Pick one, ask for others or write your own, and the AI takes the story there.
- **Auto story.** The story writes itself as you read, about five pages ahead, and waits when you stop. Tell it what you would like to happen, or ask for the end.
- **Second reader.** Another reader, with a model of its own if you like, rereads a chapter when you ask, or every new one, and suggests small corrections. You see each one on the page, then accept or refuse it.
- **Export.** Save a book as an EPUB for e-readers, or as a PDF in paperback format to print, with its cover and pictures.
- **Story memory.** Characters, places, relationships, events, objects, rules of the world and notes. The AI reads it before it writes, and adds to it. It stays closed, behind a warning, so that it spoils nothing.
- **Faces.** Every new character gets a portrait, unless you prefer not.
- **Who is here.** A panel lists the characters of the pages you are reading, their role, what they are to the main character and why they are there, without spoiling what follows.
- **Your files.** Drop pictures, PDFs, Word documents or texts on the book, and the AI works from them. It can also print your pictures in the book or on its cover.
- **Facts.** The AI looks things up on the web when the story leans on something real, and shows its sources.
- **Skills.** Instructions that teach the AI how to begin a book, hold a reader, plant a twist, write dialogue, polish, illustrate and more. They are lessons with steps and examples, so that small, cheap models can follow them. Add your own as Markdown files: see [Writing skills](docs/SKILLS.md).
- **Your look.** Three themes, accents, six typefaces, paper colours and texture, margins, text size, page-turn effects.
- **English and French**, and each book has its own language.

![A page turning](docs/images/turning.png)

## Your data

Books are plain JSON and Markdown files in `Documents\BookMark`. BookMark sends them nowhere, except for what a request to the AI needs, which goes to OpenRouter and to the model you chose. When the AI looks something up, its question also goes to the search engine [Exa](https://exa.ai), through OpenRouter. You can switch that off. If OneDrive backs up your Documents folder, it backs up your books too. The key is kept in the Windows credential manager. What each request cost is noted in `%APPDATA%\BookMark\expenses.jsonl`, for the Spending page. There is no telemetry.

## Keyboard

| Key | Action |
| --- | --- |
| `←` `→`, `Page Up` `Page Down`, `Space` | Turn the page |
| `↑` `↓`, `Ctrl` with `+` `-` or the wheel | Scroll, and change the size of the text, in the scrolling reader. The size also changes on the full screen |
| `F11`, `Esc` | Read on the full screen, and leave it |
| `Home` `End` | First or last page |
| `Enter`, `Shift+Enter` | Send the message, new line |
| `Ctrl+,` | Settings |
| `Ctrl+Q` | Quit |

## Build it

You need [Rust](https://rustup.rs) and the Visual Studio C++ build tools.

```powershell
cargo run -p bookmark-app
```

[Architecture](docs/ARCHITECTURE.md) explains how the code is organised and where to add things, [Contributing](CONTRIBUTING.md) how to work on it, and [Releasing](docs/RELEASING.md) how a version is published.

The typefaces in `assets/fonts` are under the SIL Open Font License; their licences are next to them.
