use bookmark_ui::{ActiveTokens as _, IconName, Row, Section, Toggle};
use gpui::{
    AnyElement, Context, IntoElement, ParentElement as _, Styled as _, div,
    prelude::FluentBuilder as _, px, relative, rems,
};
use gpui_component::{
    Disableable as _, Icon,
    button::{Button, ButtonVariants as _},
    text::TextView,
    v_flex,
};

use super::SettingsView;
use crate::{
    news,
    preferences::{change, settings},
    services::services,
    tr,
    updates::{Status, updates},
};

impl SettingsView {
    pub(super) fn about(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.tokens();
        let status = updates(cx).read(cx).status.clone();
        let hint = match &status {
            Status::Idle => tr!("about.idle"),
            Status::Checking => tr!("about.checking"),
            Status::UpToDate => tr!("about.up_to_date"),
            Status::Available(release) => tr!("about.available", version = release.version),
            Status::Downloading(progress) => {
                tr!("shell.updating", percent = (progress * 100.0) as u32)
            }
            Status::Failed => tr!("about.failed"),
        };
        let busy = matches!(status, Status::Checking | Status::Downloading(_));
        let button = if matches!(status, Status::Available(_)) {
            Button::new("install")
                .primary()
                .icon(Icon::new(IconName::Download))
                .label(tr!("about.install"))
                .on_click(|_, _, cx| updates(cx).update(cx, |u, cx| u.install_update(cx)))
        } else {
            Button::new("check")
                .icon(Icon::new(IconName::RefreshCw))
                .label(tr!("about.check"))
                .disabled(busy)
                .on_click(|_, _, cx| updates(cx).update(cx, |u, cx| u.check(false, cx)))
        };
        let version = Section::new("BookMark")
            .child(
                Row::new(tr!("about.version", version = env!("CARGO_PKG_VERSION")))
                    .hint(hint)
                    .child(button),
            )
            .when_some(
                match &status {
                    Status::Downloading(progress) => Some(*progress),
                    _ => None,
                },
                |this, progress| {
                    this.child(
                        div().h(px(4.0)).w_full().rounded_full().bg(t.hover).child(
                            div()
                                .h_full()
                                .w(relative(progress.clamp(0.0, 1.0)))
                                .rounded_full()
                                .bg(t.accent),
                        ),
                    )
                },
            )
            .when_some(
                match &status {
                    Status::Available(release) if !release.notes.trim().is_empty() => {
                        Some(release.notes.clone())
                    }
                    _ => None,
                },
                |this, notes| {
                    this.child(
                        div()
                            .text_size(rems(0.95))
                            .text_color(t.soft)
                            .child(TextView::markdown("notes", notes)),
                    )
                },
            )
            .child(Row::new(tr!("about.automatic")).hint(tr!("about.automatic_hint")).child(
                Toggle::new(
                    "check-for-updates",
                    tr!("about.automatic"),
                    settings(cx).general.check_for_updates,
                    |value, _, cx| {
                        change(cx, |settings| settings.general.check_for_updates = value)
                    },
                ),
            ));
        let help = Section::new(tr!("about.discover"))
            .child(
                Row::new(tr!("news.title")).hint(tr!("about.news_hint")).child(
                    Button::new("news")
                        .icon(Icon::new(IconName::Sparkles))
                        .label(tr!("about.read"))
                        .on_click(|_, window, cx| news::open(window, cx)),
                ),
            )
            .child(
                Row::new(tr!("about.tour")).hint(tr!("about.tour_hint")).child(
                    Button::new("tour")
                        .icon(Icon::new(IconName::MapPin))
                        .label(tr!("about.start"))
                        .on_click(|_, window, cx| news::start_tour(true, window, cx)),
                ),
            );
        let paths = &services(cx).paths;
        let folder = |id: &'static str, path: std::path::PathBuf| {
            Button::new(id)
                .icon(Icon::new(IconName::FolderOpen))
                .label(tr!("about.open"))
                .on_click(move |_, _, cx| cx.open_with_system(&path))
        };
        let files = Section::new(tr!("about.files"))
            .child(
                Row::new(tr!("about.books"))
                    .hint(paths.library.display().to_string())
                    .child(folder("open-books", paths.library.clone())),
            )
            .child(
                Row::new(tr!("about.logs"))
                    .hint(tr!("about.logs_hint"))
                    .child(folder("open-logs", paths.logs.clone())),
            );
        let project = Section::new(tr!("about.project")).child(
            Row::new(tr!("about.source")).child(
                Button::new("source")
                    .icon(Icon::new(IconName::ExternalLink))
                    .label("GitHub")
                    .on_click(|_, _, cx| cx.open_url(env!("CARGO_PKG_REPOSITORY"))),
            ),
        );
        v_flex().gap_6().child(version).child(help).child(files).child(project).into_any_element()
    }
}
