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

pub struct Covers {
    printed: HashMap<BookId, Printed>,
}

struct Installed(Entity<Covers>);

impl Global for Installed {}

pub fn install(cx: &mut App) {
    let covers = cx.new(|_| Covers { printed: HashMap::new() });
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
        width: u32,
        cx: &mut Context<Self>,
    ) -> Option<Arc<RenderImage>> {
        let before = self.printed.get(&book.id);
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
        self.printed.insert(book.id.clone(), Printed { look: look.clone(), image: image.clone() });
        let id = book.id.clone();
        let services = services(cx);
        let worker = services.clone();
        let wanted = look.clone();
        let drawn = services.press.run({
            let id = id.clone();
            move |typesetter| {
                let picture = picture(&worker, &id, &look);
                let cover = Cover {
                    title: &look.title,
                    author: &look.author,
                    palette: look.cover.palette,
                    picture: picture.as_ref(),
                };
                texture(typesetter.cover(&cover, look.width as f32 / PAGE_WIDTH))
            }
        });
        cx.spawn(async move |this, cx| {
            let Some(image) = drawn.await else { return };
            let _ = this.update(cx, |this, cx| {
                // Another look may have been asked for in the meantime.
                let Some(printed) = this.printed.get_mut(&id).filter(|p| p.look == wanted) else {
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
}

fn picture(services: &Services, book: &BookId, look: &Look) -> Option<bookmark_typeset::RgbaImage> {
    let (_, bytes) = services.library.image(book, look.cover.image.as_ref()?).ok()?;
    let image = image::load_from_memory(&bytes)
        .inspect_err(|error| tracing::warn!(%error, "a cover picture could not be read"))
        .ok()?;
    Some(image.to_rgba8())
}
