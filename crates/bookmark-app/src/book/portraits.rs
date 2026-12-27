//! Faces of the characters: loads them, and has them drawn one after the other.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
};

use bookmark_core::{
    Error, Library, Result,
    cast::initial,
    context::{ContextEntry, ContextKind},
    id::{BookId, ContextId, ImageId},
};
use gpui::{App, AppContext as _, Context, EventEmitter, RenderImage, SharedString};

use crate::{i18n::describe_code, preferences::settings, press::texture, services::services};

/// Drawn at the same time.
const MOST_AT_ONCE: usize = 3;

/// A portrait was drawn or removed: the book has to be read again.
pub struct Changed;

pub struct Portraits {
    book: BookId,
    faces: HashMap<ContextId, ImageId>,
    /// By picture and size in device pixels. `None` while it is read, or if it cannot be.
    images: HashMap<(ImageId, u32), Option<Arc<RenderImage>>>,
    /// Characters that are not new any more.
    known: HashSet<ContextId>,
    waiting: VecDeque<ContextId>,
    drawing: HashSet<ContextId>,
    /// Why a portrait could not be drawn.
    failures: HashMap<ContextId, &'static str>,
}

impl EventEmitter<Changed> for Portraits {}

impl Portraits {
    pub fn new(book: BookId, entries: &[ContextEntry], cx: &mut Context<Self>) -> Self {
        cx.on_release(|this, cx| {
            for image in this.images.drain().filter_map(|(_, image)| image) {
                cx.drop_image(image, None);
            }
        })
        .detach();
        let mut portraits = Self {
            book,
            faces: HashMap::new(),
            images: HashMap::new(),
            known: entries.iter().map(|entry| entry.id.clone()).collect(),
            waiting: VecDeque::new(),
            drawing: HashSet::new(),
            failures: HashMap::new(),
        };
        portraits.look(entries);
        portraits
    }

    fn look(&mut self, entries: &[ContextEntry]) {
        let face = |entry: &ContextEntry| Some((entry.id.clone(), entry.data.portrait.clone()?));
        self.faces = entries.iter().filter_map(face).collect();
    }

    /// Everybody is new to a book that is about to begin.
    pub fn begin(&mut self) {
        self.known.clear();
    }

    /// Reads the memory of the story again. Characters it has gained since are drawn, once
    /// the writer has said all there is to say about them.
    pub fn meet(&mut self, entries: &[ContextEntry], ready: bool, cx: &mut Context<Self>) {
        self.look(entries);
        for id in newcomers(entries, &mut self.known) {
            if settings(cx).ai.portraits {
                self.waiting.push_back(id);
            }
        }
        self.waiting.retain(|id| entries.iter().any(|entry| entry.id == *id));
        if ready {
            self.go_on(cx);
        }
        cx.notify();
    }

    /// A character the author has just added, and whether they want a portrait.
    pub fn introduce(&mut self, id: &ContextId, wanted: bool, cx: &mut Context<Self>) {
        self.known.insert(id.clone());
        if wanted {
            self.draw(id.clone(), cx);
        }
    }

    pub fn go_on(&mut self, cx: &mut Context<Self>) {
        while self.drawing.len() < MOST_AT_ONCE
            && let Some(id) = self.waiting.pop_front()
        {
            self.draw(id, cx);
        }
    }

    pub fn draw(&mut self, id: ContextId, cx: &mut Context<Self>) {
        if !self.drawing.insert(id.clone()) {
            return;
        }
        self.waiting.retain(|other| *other != id);
        self.failures.remove(&id);
        cx.notify();
        let services = services(cx);
        let worker = services.clone();
        let ai = settings(cx).ai.clone();
        let (book, character) = (self.book.clone(), id.clone());
        let drawn =
            services.spawn(async move { worker.agent.draw_portrait(&book, &character, &ai).await });
        cx.spawn(async move |this, cx| {
            let result = drawn.await;
            let _ = this.update(cx, |this, cx| {
                this.drawing.remove(&id);
                match result {
                    Ok(Ok(())) => cx.emit(Changed),
                    Ok(Err(error)) => {
                        tracing::warn!(%error, "a portrait could not be drawn");
                        this.failures.insert(id, error.code());
                        // The next ones would fail in the same way, and may cost money.
                        if !matches!(error, Error::Invalid(_) | Error::Refused(_)) {
                            this.waiting.clear();
                        }
                    }
                    Err(error) => tracing::error!(%error, "a portrait was given up"),
                }
                this.go_on(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn remove(&mut self, id: &ContextId, cx: &mut Context<Self>) -> Result<()> {
        services(cx).library.set_portrait(&self.book, id, None)?;
        self.faces.remove(id);
        self.failures.remove(id);
        cx.emit(Changed);
        cx.notify();
        Ok(())
    }

    pub fn has(&self, id: &ContextId) -> bool {
        self.faces.contains_key(id)
    }

    pub fn is_drawing(&self, id: &ContextId) -> bool {
        self.drawing.contains(id) || self.waiting.contains(id)
    }

    pub fn failure(&self, id: &ContextId) -> Option<SharedString> {
        self.failures.get(id).map(|code| describe_code(code))
    }

    /// The portrait of a character, this many device pixels wide, once it has been read.
    pub fn picture(
        &mut self,
        id: &ContextId,
        width: u32,
        cx: &mut Context<Self>,
    ) -> Option<Arc<RenderImage>> {
        let face = self.faces.get(id)?.clone();
        let key = (face.clone(), width);
        if let Some(image) = self.images.get(&key) {
            return image.clone();
        }
        self.images.insert(key.clone(), None);
        let library = services(cx).library.clone();
        let book = self.book.clone();
        let read = cx.background_spawn(async move { read(&library, &book, &face, width) });
        cx.spawn(async move |this, cx| {
            let image = read.await;
            let _ = this.update(cx, |this, cx| {
                this.images.insert(key, image);
                cx.notify();
            });
        })
        .detach();
        None
    }
}

/// Characters met for the first time. Everybody is known afterwards.
fn newcomers(entries: &[ContextEntry], known: &mut HashSet<ContextId>) -> Vec<ContextId> {
    let mut new = Vec::new();
    for entry in entries {
        if known.insert(entry.id.clone())
            && entry.data.kind == ContextKind::Character
            && entry.data.portrait.is_none()
        {
            new.push(entry.id.clone());
        }
    }
    new
}

fn read(library: &Library, book: &BookId, face: &ImageId, width: u32) -> Option<Arc<RenderImage>> {
    let decoded = library.image(book, face).and_then(|(_, bytes)| {
        image::load_from_memory(&bytes).map_err(|error| Error::Invalid(error.to_string()))
    });
    let picture =
        decoded.inspect_err(|error| tracing::warn!(%error, "a portrait could not be read")).ok()?;
    let filter = image::imageops::FilterType::Lanczos3;
    Some(texture(picture.resize_to_fill(width, width, filter).to_rgba8()))
}

/// Width of a picture on this screen, in device pixels.
pub fn pixels(width: gpui::Pixels, window: &gpui::Window) -> u32 {
    (f32::from(width) * window.scale_factor()).ceil() as u32
}

/// The look of a character: the portrait, or their initial while there is none.
pub fn face(
    portraits: &gpui::Entity<Portraits>,
    id: Option<&ContextId>,
    name: &str,
    width: gpui::Pixels,
    window: &gpui::Window,
    cx: &mut App,
) -> gpui::Div {
    let pixels = pixels(width, window);
    let (image, busy) = id.map_or((None, false), |id| {
        portraits.update(cx, |portraits, cx| {
            (portraits.picture(id, pixels, cx), portraits.is_drawing(id))
        })
    });
    bookmark_ui::portrait(initial(name).into(), image, busy, width, cx)
}

#[cfg(test)]
mod tests {
    use bookmark_core::context::ContextData;

    use super::*;

    fn entry(kind: ContextKind) -> ContextEntry {
        ContextEntry {
            id: ContextId::new(),
            data: ContextData {
                kind,
                name: "Ada".into(),
                summary: String::new(),
                details: String::new(),
                pinned: false,
                related: Vec::new(),
                portrait: None,
            },
        }
    }

    #[test]
    fn only_new_characters_without_a_face_are_drawn_and_only_once() {
        let mut drawn = entry(ContextKind::Character);
        drawn.data.portrait = Some(ImageId::new());
        let old = entry(ContextKind::Character);
        let mut known = HashSet::from([old.id.clone()]);
        let new = entry(ContextKind::Character);
        let entries = [old, drawn, entry(ContextKind::Place), new.clone()];
        assert_eq!(newcomers(&entries, &mut known), [new.id]);
        assert!(newcomers(&entries, &mut known).is_empty());
    }
}
