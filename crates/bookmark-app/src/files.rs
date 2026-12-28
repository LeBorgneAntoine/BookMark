//! Files the author gives to the AI: dropped on the window, pasted, or chosen.

use std::{path::PathBuf, sync::Arc};

use bookmark_core::{
    Library, Result,
    attachment::{Attachment, Content, Given},
    id::BookId,
};
use bookmark_import::Unreadable;
use bookmark_ui::{ActiveTokens as _, IconName, icon_button};
use gpui::{
    AnyElement, AppContext as _, ClipboardEntry, ClipboardItem, Context, Div, DragMoveEvent,
    Entity, ExternalPaths, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    PathPromptOptions, Render, RenderImage, SharedString, Styled as _, StyledImage as _,
    Subscription, Window, div, img, prelude::FluentBuilder as _, px, rems,
};
use gpui_component::{Icon, Sizable as _, button::Button, h_flex, spinner::Spinner, v_flex};

use crate::{
    book::prompt::model_name,
    preferences::{Preferences, settings},
    press::texture,
    services::services,
    settings::Page,
    shell::{Destination, navigate},
    tr,
};

/// More at once would be a request nobody can answer well.
const MOST: usize = 10;
/// Side of the small pictures, in device pixels: twice what is shown.
const THUMBNAIL: u32 = 64;

/// Why a file is not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refusal {
    Folder,
    /// It is not there any more, or may not be opened.
    Closed,
    Unreadable(Unreadable),
    TooMany,
}

impl Refusal {
    fn describe(self, name: &str) -> SharedString {
        match self {
            Self::Folder => tr!("files.folder", name = name),
            Self::Closed => tr!("files.closed", name = name),
            Self::TooMany => tr!("files.too_many", count = MOST),
            Self::Unreadable(Unreadable::Unknown) => tr!("files.unknown", name = name),
            Self::Unreadable(Unreadable::TooLarge) => tr!("files.too_large", name = name),
            Self::Unreadable(Unreadable::Empty) => tr!("files.empty", name = name),
            Self::Unreadable(Unreadable::Damaged) => tr!("files.damaged", name = name),
        }
    }
}

struct Item {
    /// Stays the same when others are removed.
    key: usize,
    name: String,
    /// `None` while it is read.
    given: Option<Given>,
    thumbnail: Option<Arc<RenderImage>>,
}

/// The files that will go with the next request.
pub struct Files {
    items: Vec<Item>,
    next_key: usize,
    /// What could not be taken.
    problem: Option<SharedString>,
    /// Whether files are being held over the window. Only true while [`Self::is_dragged`]
    /// agrees: nobody says when they leave.
    dragged: bool,
    /// The writer that was asked whether it can see, and its answer.
    sight: Option<(String, bool)>,
    /// Whether they are shown in a form, which would be lost by going to the settings.
    in_form: bool,
    _preferences: Subscription,
}

impl Files {
    pub fn new(cx: &mut Context<Self>) -> Self {
        cx.on_release(|this, cx| {
            for image in this.items.drain(..).filter_map(|item| item.thumbnail) {
                cx.drop_image(image, None);
            }
        })
        .detach();
        Self {
            items: Vec::new(),
            next_key: 0,
            problem: None,
            dragged: false,
            sight: None,
            in_form: false,
            _preferences: cx.observe_global::<Preferences>(|this, cx| this.look(cx)),
        }
    }

    pub fn in_form(cx: &mut Context<Self>) -> Self {
        Self { in_form: true, ..Self::new(cx) }
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Whether a file is still being read: the request has to wait for it.
    pub fn is_reading(&self) -> bool {
        self.items.iter().any(|item| item.given.is_none())
    }

    pub fn is_dragged(&self, cx: &gpui::App) -> bool {
        self.dragged && cx.has_active_drag()
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        for image in self.items.drain(..).filter_map(|item| item.thumbnail) {
            cx.drop_image(image, None);
        }
        self.problem = None;
        cx.notify();
    }

    fn remove(&mut self, key: usize, cx: &mut Context<Self>) {
        let Some(index) = self.items.iter().position(|item| item.key == key) else { return };
        if let Some(image) = self.items.remove(index).thumbnail {
            cx.drop_image(image, None);
        }
        cx.notify();
    }

    pub fn add_paths(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        self.dragged = false;
        self.problem = None;
        for path in paths {
            let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
            let path = path.clone();
            self.add(name, move || read(&path), cx);
        }
        cx.notify();
    }

    /// Takes the pictures and files of the clipboard. Returns whether there were any: a text
    /// belongs in the prompt.
    pub fn paste(&mut self, clipboard: &ClipboardItem, cx: &mut Context<Self>) -> bool {
        let entries = clipboard.entries();
        let is_text = entries.iter().any(|entry| matches!(entry, ClipboardEntry::String(_)));
        let mut taken = false;
        for entry in entries {
            match entry {
                ClipboardEntry::ExternalPaths(paths) if !paths.paths().is_empty() => {
                    self.add_paths(paths.paths(), cx);
                    taken = true;
                }
                // Office programs copy a picture of the text next to it.
                ClipboardEntry::Image(image) if !is_text => {
                    let bytes = image.bytes.clone();
                    self.problem = None;
                    let read = move || bookmark_import::read(&bytes).map_err(Refusal::Unreadable);
                    self.add(tr!("files.pasted").into(), read, cx);
                    taken = true;
                }
                _ => {}
            }
        }
        taken
    }

    pub fn choose(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(tr!("files.attach")),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let _ = this.update(cx, |this, cx| this.add_paths(&paths, cx));
        })
        .detach();
    }

    /// Brings back the files of an earlier request.
    pub fn put_back(&mut self, book: &BookId, files: &[Attachment], cx: &mut Context<Self>) {
        self.clear(cx);
        for file in files.iter().cloned() {
            let library = services(cx).library.clone();
            let book = book.clone();
            let read = move || {
                let given = match &file.content {
                    Content::Picture(id) => {
                        library.image(&book, id).map(|(_, bytes)| Given::Picture(bytes))
                    }
                    Content::Document(id) => library.document(&book, id).map(Given::Document),
                };
                given.map_err(|error| {
                    tracing::warn!(%error, "a file could not be brought back");
                    Refusal::Closed
                })
            };
            self.add(file.name.clone(), read, cx);
        }
    }

    /// Has the book keep the files, to send them with a request.
    pub fn keep(&self, library: &Library, book: &BookId) -> Result<Vec<Attachment>> {
        let ready = self.items.iter().filter_map(|item| Some((&item.name, item.given.as_ref()?)));
        ready.map(|(name, given)| library.keep_file(book, name, given)).collect()
    }

    fn add(
        &mut self,
        name: String,
        read: impl FnOnce() -> Result<Given, Refusal> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.items.len() >= MOST {
            self.problem = Some(Refusal::TooMany.describe(&name));
            return;
        }
        let name = unique(name, |name| self.items.iter().any(|item| item.name == name));
        let key = self.next_key;
        self.next_key += 1;
        self.items.push(Item { key, name, given: None, thumbnail: None });
        let read = cx.background_spawn(async move {
            let given = read()?;
            let thumbnail = match &given {
                Given::Picture(bytes) => thumbnail(bytes),
                Given::Document(_) => None,
            };
            Ok((given, thumbnail))
        });
        cx.spawn(async move |this, cx| {
            let read = read.await;
            let _ = this.update(cx, |this, cx| {
                // The author may have removed it in the meantime.
                let Some(index) = this.items.iter().position(|item| item.key == key) else {
                    return;
                };
                match read {
                    Ok((given, thumbnail)) => {
                        this.items[index].given = Some(given);
                        this.items[index].thumbnail = thumbnail;
                    }
                    Err(refusal) => {
                        let item = this.items.remove(index);
                        this.problem = Some(Refusal::describe(refusal, &item.name));
                    }
                }
                this.look(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Finds out whether the writer can see the pictures.
    fn look(&mut self, cx: &mut Context<Self>) {
        if !self.items.iter().any(|item| matches!(item.given, Some(Given::Picture(_)))) {
            return;
        }
        let model = settings(cx).ai.text_model.clone();
        if self.sight.as_ref().is_some_and(|(known, _)| *known == model) {
            return;
        }
        let services = services(cx);
        let router = services.openrouter.clone();
        let asked = model.clone();
        let sees = services.spawn(async move {
            use bookmark_core::ai::TextModel as _;
            router.sees_pictures(&asked).await
        });
        cx.spawn(async move |this, cx| {
            let Ok(sees) = sees.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.sight = Some((model, sees));
                cx.notify();
            });
        })
        .detach();
    }

    /// The writer, when it will not see the pictures it is given.
    fn blind_writer(&self, cx: &gpui::App) -> Option<SharedString> {
        let (model, sees) = self.sight.as_ref()?;
        let has_picture =
            self.items.iter().any(|item| matches!(item.given, Some(Given::Picture(_))));
        (!sees && has_picture && *model == settings(cx).ai.text_model).then(|| model_name(model))
    }

    fn chip(&self, item: &Item, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = cx.tokens();
        let key = item.key;
        let sign = match (&item.given, &item.thumbnail) {
            (None, _) => Spinner::new().small().into_any_element(),
            (_, Some(image)) => img(image.clone())
                .size(px(26.0))
                .rounded(px(5.0))
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            (Some(_), None) => Icon::new(IconName::FileText).small().into_any_element(),
        };
        h_flex()
            .gap_1()
            .h(px(34.0))
            .pl_1()
            .pr(px(2.0))
            .rounded(px(9.0))
            .bg(t.hover)
            .text_size(rems(0.86))
            .child(h_flex().size(px(26.0)).flex_none().justify_center().child(sign))
            .child(div().max_w(px(190.0)).truncate().child(item.name.clone()))
            .child(
                icon_button(("remove-file", key), IconName::X, tr!("files.remove"))
                    .xsmall()
                    .on_click(cx.listener(move |this, _, _, cx| this.remove(key, cx))),
            )
    }
}

impl Render for Files {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens();
        let chips: Vec<_> = self.items.iter().map(|item| self.chip(item, cx)).collect();
        let blind = self.blind_writer(cx);
        if chips.is_empty() && self.problem.is_none() {
            return div().into_any_element();
        }
        v_flex()
            .w_full()
            .gap_1()
            .px_1()
            .when(!chips.is_empty(), |this| {
                this.child(h_flex().flex_wrap().gap_1().children(chips))
            })
            .children(blind.map(|model| {
                h_flex()
                    .gap_2()
                    .px_1()
                    .text_size(rems(0.86))
                    .text_color(t.soft)
                    .child(Icon::new(IconName::EyeOff).small())
                    .child(div().flex_1().min_w_0().child(tr!("files.blind", model = model)))
                    .when(!self.in_form, |this| {
                        this.child(Button::new("see").xsmall().label(tr!("prompt.model")).on_click(
                            |_, window, cx| {
                                navigate(Destination::Settings(Page::Ai), window, cx);
                            },
                        ))
                    })
            }))
            .children(self.problem.clone().map(|problem| {
                h_flex()
                    .gap_2()
                    .pl_2()
                    .pr(px(2.0))
                    .py(px(3.0))
                    .rounded(px(9.0))
                    .bg(t.danger.opacity(0.12))
                    .text_size(rems(0.86))
                    .child(div().flex_1().min_w_0().child(problem))
                    .child(
                        icon_button("close-problem", IconName::X, tr!("common.close"))
                            .xsmall()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.problem = None;
                                cx.notify();
                            })),
                    )
            }))
            .into_any_element()
    }
}

/// Lets files be dropped anywhere on `area`. What is under the pointer does not matter: a sheet
/// of glass comes over everything as soon as files are held over the window.
pub fn takes_files<T: gpui::InteractiveElement + gpui::ParentElement>(
    area: T,
    files: &Entity<Files>,
    dropped: impl Fn(&mut Window, &mut gpui::App) + 'static,
    cx: &gpui::App,
) -> T {
    let over = files.clone();
    let area = area.on_drag_move(move |_: &DragMoveEvent<ExternalPaths>, _, cx| {
        over.update(cx, |files, cx| {
            if !std::mem::replace(&mut files.dragged, true) {
                cx.notify();
            }
        });
    });
    let glass = files.read(cx).is_dragged(cx).then(|| {
        let files = files.clone();
        div().id("glass").absolute().inset_0().occlude().on_drop(
            move |paths: &ExternalPaths, window, cx| {
                files.update(cx, |files, cx| files.add_paths(paths.paths(), cx));
                dropped(window, cx);
            },
        )
    });
    area.children(glass)
}

/// Says that files can be let go, over the place they will go to.
pub fn invitation(files: &Entity<Files>, cx: &gpui::App) -> Option<Div> {
    let t = cx.tokens();
    files.read(cx).is_dragged(cx).then(|| {
        h_flex()
            .absolute()
            .inset_0()
            .justify_center()
            .gap_2()
            .rounded(px(16.0))
            .bg(t.raised)
            .border_2()
            .border_dashed()
            .border_color(t.accent)
            .text_color(t.text)
            .child(Icon::new(IconName::Paperclip).small().text_color(t.accent))
            .child(tr!("files.drop"))
    })
}

/// The names of files that were sent.
pub fn names(files: &[Attachment], cx: &gpui::App) -> Option<AnyElement> {
    let t = cx.tokens();
    if files.is_empty() {
        return None;
    }
    let labels = files.iter().map(|file| {
        let icon = if file.picture().is_some() { IconName::Image } else { IconName::FileText };
        h_flex()
            .gap_1()
            .px_2()
            .py(px(2.0))
            .rounded_full()
            .bg(t.hover)
            .text_size(rems(0.8))
            .text_color(t.soft)
            .child(Icon::new(icon).xsmall())
            .child(div().max_w(px(240.0)).truncate().child(file.name.clone()))
    });
    Some(h_flex().flex_wrap().justify_end().gap_1().children(labels).into_any_element())
}

fn read(path: &std::path::Path) -> Result<Given, Refusal> {
    let closed = |error: std::io::Error| {
        tracing::warn!(%error, "a file could not be opened");
        Refusal::Closed
    };
    let about = std::fs::metadata(path).map_err(closed)?;
    if about.is_dir() {
        return Err(Refusal::Folder);
    }
    if about.len() > bookmark_import::MAX_FILE {
        return Err(Refusal::Unreadable(Unreadable::TooLarge));
    }
    let bytes = std::fs::read(path).map_err(closed)?;
    bookmark_import::read(&bytes).map_err(Refusal::Unreadable)
}

fn thumbnail(bytes: &[u8]) -> Option<Arc<RenderImage>> {
    let picture = image::load_from_memory(bytes).ok()?;
    let filter = image::imageops::FilterType::Triangle;
    Some(texture(picture.resize_to_fill(THUMBNAIL, THUMBNAIL, filter).to_rgba8()))
}

/// Two files of the same name could not be told apart: the second becomes `name (2).txt`.
fn unique(name: String, is_taken: impl Fn(&str) -> bool) -> String {
    if !is_taken(&name) {
        return name;
    }
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, format!(".{extension}")),
        _ => (name.as_str(), String::new()),
    };
    (2..)
        .map(|number| format!("{stem} ({number}){extension}"))
        .find(|name| !is_taken(name))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, rc::Rc};

    use bookmark_ui::theme::{Accent, Look, Scheme, apply};
    use gpui::{FileDropEvent, TestAppContext, VisualTestContext, point};

    use super::*;

    /// A place that takes files, with something in it that keeps the mouse for itself.
    struct Desk {
        files: Entity<Files>,
        dropped: Rc<Cell<u32>>,
    }

    impl Render for Desk {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let dropped = self.dropped.clone();
            let page = div().size(px(200.0)).occlude().children(invitation(&self.files, cx));
            let area = div().relative().size(px(400.0)).child(page).child(self.files.clone());
            takes_files(area, &self.files, move |_, _| dropped.set(dropped.get() + 1), cx)
        }
    }

    #[gpui::test]
    fn files_can_be_let_go_anywhere(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        cx.update(|cx| {
            gpui_component::init(cx);
            let look = Look {
                scheme: Scheme::Graphite,
                accent: Accent::Neutral,
                scale: 1.0,
                font: "Inter".into(),
            };
            apply(&look, cx);
        });
        let folder = tempfile::tempdir().unwrap();
        let notes = folder.path().join("notes.txt");
        std::fs::write(&notes, "Ada sails.").unwrap();
        let paths = ExternalPaths([notes, folder.path().to_owned()].into_iter().collect());

        let dropped = Rc::<Cell<u32>>::default();
        let counts = dropped.clone();
        let (desk, cx): (_, &mut VisualTestContext) = cx.add_window_view(|_, cx| {
            let files = cx.new(Files::new);
            cx.observe(&files, |_, _, cx| cx.notify()).detach();
            Desk { files, dropped: counts }
        });
        let files = desk.read_with(cx, |desk, _| desk.files.clone());
        let over = point(px(100.0), px(100.0));
        let held =
            |cx: &mut VisualTestContext| files.read_with(cx, |files, cx| files.is_dragged(cx));

        cx.simulate_event(FileDropEvent::Entered { position: over, paths: paths.clone() });
        assert!(held(cx), "the place says that it takes them");
        cx.simulate_event(FileDropEvent::Exited);
        assert!(!held(cx) && files.read_with(cx, |files, _| files.is_empty()));

        cx.simulate_event(FileDropEvent::Entered { position: over, paths });
        cx.simulate_event(FileDropEvent::Pending { position: over });
        cx.simulate_event(FileDropEvent::Submit { position: over });
        assert!(!held(cx) && dropped.get() == 1);
        cx.run_until_parked();
        files.read_with(cx, |files, _| {
            let text = Given::Document("Ada sails.".into());
            assert_eq!(files.items.len(), 1, "the folder is refused");
            assert_eq!(files.items[0].given.as_ref(), Some(&text));
            assert!(files.problem.is_some());
        });

        let image = |bytes: &[u8]| {
            ClipboardEntry::Image(gpui::Image::from_bytes(gpui::ImageFormat::Png, bytes.to_vec()))
        };
        let text = ClipboardEntry::String(gpui::ClipboardString::new("Ada".into()));
        let paste = |entries: Vec<ClipboardEntry>, cx: &mut VisualTestContext| {
            let clipboard = ClipboardItem { entries };
            let taken = files.update(cx, |files, cx| files.paste(&clipboard, cx));
            cx.run_until_parked();
            taken
        };
        assert!(!paste(vec![text.clone()], cx));
        assert!(!paste(vec![text, image(b"PNG")], cx), "the text is what was copied");
        files.update(cx, |files, _| files.problem = None);
        assert!(paste(vec![image(&[0, 1, 2])], cx));
        assert!(files.read_with(cx, |files, _| files.problem.is_some()));
        let paths = ExternalPaths([folder.path().join("notes.txt")].into_iter().collect());
        assert!(paste(vec![ClipboardEntry::ExternalPaths(paths)], cx));
        files.update(cx, |files, cx| {
            let names: Vec<_> = files.items.iter().map(|item| item.name.as_str()).collect();
            assert_eq!(names, ["notes.txt", "notes (2).txt"]);
            files.remove(files.items[0].key, cx);
            assert_eq!(files.items.len(), 1);
        });
    }

    #[test]
    fn files_of_the_same_name_can_be_told_apart() {
        let taken = ["ada.png", "ada (2).png", "notes", ".env"];
        let name = |name: &str| unique(name.into(), |name| taken.contains(&name));
        assert_eq!(name("ada.png"), "ada (3).png");
        assert_eq!(name("notes"), "notes (2)");
        assert_eq!(name(".env"), ".env (2)");
        assert_eq!(name("marec.png"), "marec.png");
    }

    #[test]
    fn says_why_a_file_is_not_taken() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(read(folder.path()), Err(Refusal::Folder));
        let path = folder.path().join("a.bin");
        assert_eq!(read(&path), Err(Refusal::Closed));
        std::fs::write(&path, [0, 1, 2]).unwrap();
        assert_eq!(read(&path), Err(Refusal::Unreadable(Unreadable::Unknown)));
        std::fs::write(&path, "Ada sails.").unwrap();
        assert_eq!(read(&path), Ok(Given::Document("Ada sails.".into())));
        assert!(Refusal::Folder.describe("Drafts").contains("Drafts"));
    }
}
