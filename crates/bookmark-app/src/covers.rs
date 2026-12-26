//! Covers of every book, drawn once and shared by all views.

use std::{collections::HashMap, sync::Arc};

use bookmark_core::{
    book::{self, BookSummary},
    id::BookId,
};
use bookmark_typeset::{Cover, PAGE_WIDTH, PALETTES};
use gpui::{App, AppContext as _, Context, Entity, Global, Hsla, RenderImage, Rgba};

use crate::{
    press::texture,
    services::{Services, services},
};

#[derive(Debug, Clone, PartialEq)]
struct Look {
    title: String,
    author: String,
    cover: book::Cover,
    width: u32,
}

struct Printed {
    look: Look,
    image: Option<Arc<RenderImage>>,
}

/// Where a cover is seen. Reducing a large image makes small letters jagged, so each place
/// has its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Seen {
    OnShelf,
    InReader,
}

/// Large covers kept in memory.
const MOST_LARGE: usize = 4;

pub struct Covers {
    printed: HashMap<(BookId, Seen), Printed>,
    /// Books with a large cover, the latest last.
    large: Vec<BookId>,
    /// Width last asked by the reader.
    reader: u32,
}

struct Installed(Entity<Covers>);

impl Global for Installed {}

pub fn install(cx: &mut App) {
    let covers = cx.new(|_| Covers { printed: HashMap::new(), large: Vec::new(), reader: 960 });
    cx.set_global(Installed(covers));
}

pub fn covers(cx: &App) -> Entity<Covers> {
    cx.global::<Installed>().0.clone()
}

pub fn cloth(palette: u8) -> Hsla {
    let color = PALETTES[usize::from(palette) % PALETTES.len()].cloth;
    let channel = |value: u8| f32::from(value) / 255.0;
    Rgba { r: channel(color.0), g: channel(color.1), b: channel(color.2), a: 1.0 }.into()
}

impl Covers {
    /// The cover of a book at least `width` pixels wide. While it is being drawn, returns
    /// the previous one if there is any.
    pub fn get(
        &mut self,
        book: &BookSummary,
        seen: Seen,
        width: u32,
        cx: &mut Context<Self>,
    ) -> Option<Arc<RenderImage>> {
        if seen == Seen::InReader {
            self.reader = width;
            self.keep_large(&book.id, cx);
        }
        let key = (book.id.clone(), seen);
        let before = self.printed.get(&key);
        let look = Look {
            title: book.title.clone(),
            author: book.author.clone(),
            cover: book.cover.clone(),
            width: before.map_or(0, |printed| printed.look.width).max(width),
        };
        let image = before.and_then(|printed| printed.image.clone());
        if before.is_some_and(|printed| printed.look == look) {
            return image;
        }
        self.printed.insert(key.clone(), Printed { look: look.clone(), image: image.clone() });
        let id = book.id.clone();
        let services = services(cx);
        let worker = services.clone();
        let wanted = look.clone();
        let drawn = services.press.run({
            move |typesetter| {
                let picture = picture(&worker, &id, &look);
                let cover = Cover {
                    title: &look.title,
                    author: &look.author,
                    palette: look.cover.palette,
                    picture: picture.as_ref(),
                    bound: true,
                };
                texture(typesetter.cover(&cover, look.width as f32 / PAGE_WIDTH))
            }
        });
        cx.spawn(async move |this, cx| {
            let Some(image) = drawn.await else { return };
            let _ = this.update(cx, |this, cx| {
                // Another look may have been asked for in the meantime.
                let Some(printed) = this.printed.get_mut(&key).filter(|p| p.look == wanted) else {
                    return;
                };
                if let Some(old) = printed.image.replace(image) {
                    cx.drop_image(old, None);
                }
                cx.notify();
            });
        })
        .detach();
        image
    }

    /// The large cover of a book, if there is one already.
    pub fn large(&self, book: &BookId) -> Option<Arc<RenderImage>> {
        self.printed.get(&(book.clone(), Seen::InReader))?.image.clone()
    }

    /// Draws the large cover of a book that may be opened soon.
    pub fn prepare(&mut self, book: &BookSummary, cx: &mut Context<Self>) {
        self.get(book, Seen::InReader, self.reader, cx);
    }

    fn keep_large(&mut self, book: &BookId, cx: &mut Context<Self>) {
        if self.large.last() == Some(book) {
            return;
        }
        self.large.retain(|other| other != book);
        self.large.push(book.clone());
        while self.large.len() > MOST_LARGE {
            let oldest = self.large.remove(0);
            let printed = self.printed.remove(&(oldest, Seen::InReader));
            if let Some(image) = printed.and_then(|printed| printed.image) {
                cx.drop_image(image, None);
            }
        }
    }
}

fn picture(services: &Services, book: &BookId, look: &Look) -> Option<bookmark_typeset::RgbaImage> {
    let (_, bytes) = services.library.image(book, look.cover.image.as_ref()?).ok()?;
    let image = image::load_from_memory(&bytes)
        .inspect_err(|error| tracing::warn!(%error, "a cover picture could not be read"))
        .ok()?;
    Some(image.to_rgba8())
}
