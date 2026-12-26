//! Writing a story a few pages ahead of its reader, one part at a time.
//!
//! The model answers with plain prose rather than with tools: it can be shown from the first
//! word whatever the provider does with tool calls, and small models write it better. What
//! else is needed comes after it between tags, and nothing is lost if they are missing.

use bookmark_core::{
    Error, Result,
    ai::{ChatRequest, FinishReason, Message, StreamEvent},
    auto::{Place, WrittenPart},
    book::{Book, Division, count_words},
    context::{ContextData, ContextEntry, ContextKind, find_by_name},
    id::ChapterId,
};
use tokio_util::sync::CancellationToken;

use crate::{
    events::{AgentEvent, Change, ProseMode},
    prompt,
    run::{Agent, Emit, End, Transcript},
    tools::ToolContext,
};

/// The skill that writes the next part of a story. A request with it leaves no trace in the
/// conversation: there would be one every few pages.
pub const AUTO_SKILL: &str = "auto-story";
/// What a part is called among the actions.
pub const CONTINUE_STORY: &str = "continue_story";

const ATTEMPTS: usize = 2;
/// Fewer words are an excuse or a question, not a part of a story.
const FEWEST_WORDS: u32 = 60;
const FEWEST_IN_A_POEM: u32 = 5;
const LONGEST_NOTES: usize = 4_000;
const MOST_MEMORIES: usize = 4;
/// Characters of a first line that can be a title.
const LONGEST_TITLE: usize = 80;

const SUMMARY: &str = "summary";
const MEMORY: &str = "memory";
const NOTES: &str = "notes";
const TAGS: [&str; 3] = [SUMMARY, MEMORY, NOTES];

/// An answer, complete or not.
#[derive(Debug, PartialEq)]
struct Reading<'a> {
    /// `None` until the first line tells.
    title: Option<&'a str>,
    /// What can already be printed. It only ever grows.
    prose: &'a str,
}

/// Separates the prose from what surrounds it. `opens` says that a title is expected.
fn read(answer: &str, opens: bool, complete: bool) -> Reading<'_> {
    let nothing = Reading { title: None, prose: "" };
    let text = answer.trim_start();
    let line = text.split('\n').next().unwrap_or_default();
    let known = complete || line.len() < text.len();
    let (title, rest) = if text.starts_with('#') || (opens && text.starts_with("**")) {
        if !known {
            return nothing;
        }
        (line, &text[line.len()..])
    } else if opens {
        if !known && line.chars().count() <= LONGEST_TITLE {
            return nothing;
        }
        let bare = line.trim_end();
        let is_title =
            bare.chars().count() <= LONGEST_TITLE && bare.ends_with(char::is_alphanumeric);
        if is_title { (line, &text[line.len()..]) } else { ("", text) }
    } else {
        ("", text)
    };
    let mut prose = rest.trim_start();
    if opens {
        prose = without_break(prose.strip_prefix("***").unwrap_or(prose)).trim_start();
    }
    let end = prose
        .match_indices('<')
        .find(|(at, _)| begins_tag(&prose[*at..], complete))
        .map_or(prose.len(), |(at, _)| at);
    Reading { title: Some(clean_title(title)), prose: prose[..end].trim_end() }
}

/// A scene break belongs between two scenes, never around a part.
fn without_break(text: &str) -> &str {
    let text = text.trim_end();
    text.strip_suffix("***").or_else(|| text.strip_suffix("\n---")).unwrap_or(text).trim_end()
}

fn begins_tag(text: &str, complete: bool) -> bool {
    TAGS.iter().any(|tag| {
        let tag = format!("<{tag}>");
        let shown = text.len().min(tag.len());
        let same = text.as_bytes()[..shown].eq_ignore_ascii_case(&tag.as_bytes()[..shown]);
        same && (shown == tag.len() || !complete)
    })
}

/// What a tag holds, even if it was never closed.
fn tagged<'a>(answer: &'a str, tag: &str) -> &'a str {
    // Lowercasing ASCII only keeps every position.
    let lower = answer.to_ascii_lowercase();
    let open = format!("<{tag}>");
    let Some(start) = lower.find(&open).map(|at| at + open.len()) else { return "" };
    let end = lower[start..].find('<').map_or(answer.len(), |at| start + at);
    answer[start..end].trim()
}

/// "## Chapter 4: The Hook" becomes "The Hook": the book prints the number itself.
fn clean_title(line: &str) -> &str {
    let marks = |c: char| c.is_whitespace() || matches!(c, '#' | '*' | '"' | '“' | '”');
    let title = line.trim_matches(marks);
    match title.split_once([':', '—', '–', '-']) {
        Some((before, after))
            if before.split_whitespace().count() <= 2
                && before.chars().any(|c| c.is_ascii_digit())
                && !after.trim().is_empty() =>
        {
            after.trim_matches(marks)
        }
        _ => title,
    }
}

/// A title for a chapter whose writer forgot it: the first words of its first sentence.
fn title_from(prose: &str) -> String {
    let sentence = prose.split(['.', '!', '?', '…']).find(|s| !s.trim().is_empty());
    let words: Vec<_> = sentence.unwrap_or_default().split_whitespace().take(5).collect();
    let title = words.join(" ");
    title.trim_matches(|c: char| !c.is_alphanumeric()).to_owned()
}

/// An interrupted text, up to its last whole sentence.
fn whole_sentences(text: &str) -> &str {
    let mut end = 0;
    let mut closed = false;
    for (at, c) in text.char_indices() {
        if closed && c.is_whitespace() {
            end = at;
        }
        closed = matches!(c, '.' | '!' | '?' | '…')
            || (closed && matches!(c, '"' | '”' | '’' | '»' | '*' | ')' | '\u{202f}' | '\u{a0}'));
    }
    if closed { text } else { text[..end].trim_end() }
}

/// "character | Odile | An examiner who lies", one on each line.
fn memories(text: &str) -> Vec<(ContextKind, &str, &str)> {
    let mut found: Vec<_> = text
        .lines()
        .filter_map(|line| {
            let mut parts = line.trim().trim_start_matches(['-', '*', ' ']).splitn(3, '|');
            let kind = parts.next()?.trim().to_lowercase();
            let kind = ContextKind::ALL.into_iter().find(|known| known.as_str() == kind)?;
            let (name, summary) = (parts.next()?.trim(), parts.next()?.trim());
            (!name.is_empty() && !summary.is_empty()).then_some((kind, name, summary))
        })
        .collect();
    found.truncate(MOST_MEMORIES);
    found
}

/// Keeps what the author wrote in detail: only the line everybody sees changes.
fn remembered(
    entries: &[ContextEntry],
    kind: ContextKind,
    name: &str,
    summary: &str,
) -> (Option<bookmark_core::id::ContextId>, ContextData) {
    match find_by_name(entries, name) {
        Some(entry) => {
            (Some(entry.id.clone()), ContextData { summary: summary.into(), ..entry.data.clone() })
        }
        None => {
            let data = ContextData {
                kind,
                name: name.into(),
                summary: summary.into(),
                details: String::new(),
                pinned: false,
                related: Vec::new(),
            };
            (None, data)
        }
    }
}

/// The chapter a part goes to, once there is one, and how much of the part was shown.
struct Printing<'a> {
    context: &'a ToolContext<'a>,
    emit: Emit<'a>,
    opens: bool,
    chapter: Option<ChapterId>,
    answer: String,
    shown: usize,
    failure: Option<Error>,
}

impl Printing<'_> {
    fn receive(&mut self, delta: &str) {
        self.answer.push_str(delta);
        if let Err(error) = self.print(false) {
            self.failure.get_or_insert(error);
        }
    }

    fn print(&mut self, complete: bool) -> Result<()> {
        let reading = read(&self.answer, self.opens, complete);
        let Some(title) = reading.title.filter(|_| reading.prose.len() > self.shown) else {
            return Ok(());
        };
        let chapter = if let Some(chapter) = &self.chapter {
            chapter.clone()
        } else {
            let title = if title.is_empty() { title_from(reading.prose) } else { title.to_owned() };
            // Too little to name the chapter after: the next words will do.
            if title.is_empty() {
                return Ok(());
            }
            let library = self.context.library;
            let chapter = library.create_chapter(self.context.book, &title, "", None)?.id;
            (self.emit)(AgentEvent::Changed { change: Change::Book });
            self.chapter.insert(chapter).clone()
        };
        let delta = reading.prose[self.shown..].to_owned();
        self.shown = reading.prose.len();
        (self.emit)(AgentEvent::Prose { chapter, mode: ProseMode::Append, delta });
        Ok(())
    }
}

impl Agent {
    pub(crate) async fn write_ahead(
        &self,
        context: &ToolContext<'_>,
        cancel: &CancellationToken,
        emit: Emit<'_>,
    ) -> Result<End> {
        let book = context.load_book()?;
        let next = book.next_part();
        let mut texts = Vec::new();
        for (index, meta) in book.chapters.iter().enumerate().filter(|(_, m)| m.word_count > 0) {
            texts.push((index + 1, context.library.chapter(context.book, &meta.id)?.content));
        }
        let entries = context.library.context(context.book)?;
        let mut messages =
            prompt::continuing(&book, &entries, &texts, &next, context.settings, context.skills);
        let mut chapter = match &next.place {
            Place::Middle(id) | Place::Planned(id) => Some(id.clone()),
            Place::New => None,
        };
        emit(AgentEvent::ToolStarted { tool: CONTINUE_STORY.into() });
        let done = |ok: bool, book: &Book, chapter: &Option<ChapterId>| {
            let target = chapter.as_ref().and_then(|id| book.chapter(id).ok());
            let target = target.map(|meta| meta.title.clone()).unwrap_or_default();
            emit(AgentEvent::ToolFinished { tool: CONTINUE_STORY.into(), target, ok });
        };
        let fewest = match book.details.division {
            Division::Poem => FEWEST_IN_A_POEM,
            _ => FEWEST_WORDS,
        };
        for _ in 0..ATTEMPTS {
            let mut printing = Printing {
                context,
                emit,
                opens: !matches!(next.place, Place::Middle(_)),
                chapter: chapter.take(),
                answer: String::new(),
                shown: 0,
                failure: None,
            };
            let request = ChatRequest {
                model: context.settings.text_model.clone(),
                messages: messages.clone(),
                tools: Vec::new(),
                temperature: context.settings.temperature,
                max_output_tokens: context.settings.max_output_tokens,
            };
            let answer = {
                let mut sink = |event: StreamEvent| {
                    if let StreamEvent::Text(delta) = event {
                        printing.receive(&delta);
                    }
                };
                tokio::select! {
                    biased;
                    () = cancel.cancelled() => None,
                    answer = self.stream(request, &mut sink) => Some(answer),
                }
            };
            if let Some(Ok(completion)) = &answer {
                context.charge(&context.settings.text_model, completion.usage);
            }
            let finish = match &answer {
                Some(Ok(completion)) => Some(completion.finish),
                _ => None,
            };
            let complete = finish
                .is_some_and(|f| !matches!(f, FinishReason::Length | FinishReason::ContentFilter));
            if complete {
                printing.print(true)?;
            }
            if let Some(error) = printing.failure.take() {
                return Err(error);
            }
            let prose = without_break(read(&printing.answer, printing.opens, complete).prose);
            chapter = printing.chapter.clone();
            let prose = if complete { prose } else { whole_sentences(prose) };
            let enough = count_words(prose) >= fewest;
            let written = chapter.clone().filter(|_| enough || (!complete && !prose.is_empty()));
            if let Some(id) = written {
                let part = WrittenPart {
                    text: prose.to_owned(),
                    summary: tagged(&printing.answer, SUMMARY).to_owned(),
                    notes: tagged(&printing.answer, NOTES).chars().take(LONGEST_NOTES).collect(),
                    wishes: book.auto.wishes.len(),
                };
                context.library.save_part(context.book, &id, &part, complete)?;
                context.ledger.add_written(&id);
                emit(AgentEvent::Changed { change: Change::Chapter { id } });
                if complete {
                    self.remember(&printing.answer, context, emit)?;
                }
            }
            done(written_enough(enough, complete), &context.load_book()?, &chapter);
            match answer {
                None => return Ok(End::Cancelled),
                Some(Err(error)) => return Err(error),
                Some(Ok(_)) if finish == Some(FinishReason::ContentFilter) => {
                    return Err(Error::Refused("content filter".into()));
                }
                // Cut by the limit on answers: what is there will be continued.
                Some(Ok(_)) if enough => {
                    if next.closes && complete && context.settings.second_reader {
                        let mut aside = Transcript::default();
                        // Stopping the reader is not stopping the writer.
                        let _ = self.review_new(context, cancel, emit, &mut aside).await;
                    }
                    return Ok(End::Finished { step_limit_reached: false });
                }
                Some(Ok(completion)) => {
                    if !completion.text.trim().is_empty() {
                        messages.push(Message::Assistant(completion));
                    }
                    messages.push(Message::User(
                        "This cannot be printed. Answer with the text of the next part itself, \
                         as asked, and nothing before it."
                            .into(),
                    ));
                    emit(AgentEvent::ToolStarted { tool: CONTINUE_STORY.into() });
                }
            }
        }
        Err(Error::Provider("the model did not go on with the story".into()))
    }

    fn remember(&self, answer: &str, context: &ToolContext<'_>, emit: Emit<'_>) -> Result<()> {
        let found = memories(tagged(answer, MEMORY));
        for (kind, name, summary) in &found {
            let entries = context.library.context(context.book)?;
            let (id, data) = remembered(&entries, *kind, name, summary);
            context.library.save_context(context.book, id, data)?;
        }
        if !found.is_empty() {
            emit(AgentEvent::Changed { change: Change::Context });
        }
        Ok(())
    }
}

/// An interrupted part is a success as far as its text goes.
fn written_enough(enough: bool, complete: bool) -> bool {
    enough || !complete
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = "## Chapter 4: The Hook\n\nShe ran < fast.\n\nThen *nothing*.\n\n\
                          <Summary>Ada runs.</summary>\n<memory>\n- character | Bo | A dog\n\
                          weather | Rain | wet\nplace | Quay |\n</memory>\n<notes>Bo bites.";

    #[test]
    fn prose_grows_word_by_word_and_tags_never_show() {
        let mut shown = String::new();
        for (end, _) in ANSWER.char_indices() {
            let reading = read(&ANSWER[..end], true, false);
            assert!(reading.prose.starts_with(&shown), "{shown:?} then {:?}", reading.prose);
            assert!(reading.prose.is_empty() || reading.title == Some("The Hook"));
            shown = reading.prose.to_owned();
        }
        assert_eq!(shown, "She ran < fast.\n\nThen *nothing*.");
        assert_eq!(tagged(ANSWER, SUMMARY), "Ada runs.");
        assert_eq!(tagged(ANSWER, NOTES), "Bo bites.", "not closed");
        assert_eq!(memories(tagged(ANSWER, MEMORY)), [(ContextKind::Character, "Bo", "A dog")]);
        assert_eq!(tagged("Only prose.", NOTES), "");
    }

    #[test]
    fn a_title_is_only_taken_where_one_is_expected() {
        let title = |text, opens| read(text, opens, true);
        assert_eq!(title("The Hook\n\nShe ran.", true).title, Some("The Hook"));
        assert_eq!(title("**The Hook**\n\nShe ran.", true).title, Some("The Hook"));
        let sentence = title("She ran.\n\nHe did not.", true);
        assert_eq!((sentence.title, sentence.prose), (Some(""), "She ran.\n\nHe did not."));
        // In the middle of a chapter a heading goes away, and text shows at once.
        assert_eq!(title("# Chapter 4\n\nShe ran.", false).prose, "She ran.");
        assert_eq!(read("She r", false, false).prose, "She r");
        assert_eq!(read("She r", true, false).title, None);
        assert_eq!(title("# Hook\n\n***\n\nShe ran.", true).prose, "She ran.");
        assert_eq!(title_from("“Run,” she said. Nobody ran."), "Run,” she said");
    }

    #[test]
    fn titles_lose_their_number_only() {
        assert_eq!(clean_title("# Chapitre 12 — Le crochet"), "Le crochet");
        assert_eq!(clean_title("# Nine Lives: an Inventory"), "Nine Lives: an Inventory");
        assert_eq!(clean_title("# Thirty-One Lanterns"), "Thirty-One Lanterns");
        assert_eq!(clean_title("# Chapter 4"), "Chapter 4");
    }

    #[test]
    fn an_interrupted_text_ends_with_a_sentence() {
        assert_eq!(whole_sentences("One. Two! Thr"), "One. Two!");
        assert_eq!(whole_sentences("“Go.” He we"), "“Go.”");
        assert_eq!(whole_sentences("«\u{a0}Va\u{a0}!\u{a0}» Il par"), "«\u{a0}Va\u{a0}!\u{a0}»");
        assert_eq!(whole_sentences("All of it."), "All of it.");
        assert_eq!(whole_sentences("No end"), "");
        assert_eq!(without_break("One.\n\n***\n"), "One.");
        assert_eq!(without_break("*** One. ***"), "*** One.");
    }
}
