use gpui::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, WindowControlArea, deferred, div,
    prelude::FluentBuilder as _, px, rgb,
};
use gpui_component::{Icon, IconName, Sizable as _, TitleBar, h_flex};

use crate::ActiveTokens as _;

/// Width of a window button.
const CONTROL: f32 = 46.0;

/// The top of the window: three slots, then the Windows buttons. Windows itself handles
/// dragging, double clicks and snap layouts.
///
/// The whole bar is a drag area, so everything that can be pressed must `occlude` it. If not,
/// Windows takes the press for the start of a drag and the click never comes.
#[derive(IntoElement)]
pub struct TopBar {
    left: Vec<AnyElement>,
    title: SharedString,
    right: Vec<AnyElement>,
    /// Accessible names of minimise, maximise, restore and close.
    labels: [SharedString; 4],
}

impl TopBar {
    pub fn new(title: impl Into<SharedString>, labels: [SharedString; 4]) -> Self {
        Self { left: Vec::new(), title: title.into(), right: Vec::new(), labels }
    }

    pub fn left(mut self, element: impl IntoElement) -> Self {
        self.left.push(element.into_any_element());
        self
    }

    pub fn right(mut self, element: impl IntoElement) -> Self {
        self.right.push(element.into_any_element());
        self
    }
}

impl RenderOnce for TopBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens();
        let [minimize, maximize, restore, close] = self.labels;
        let maximized = window.is_maximized();
        let (zoom_icon, zoom_label) = if maximized {
            (IconName::WindowRestore, restore)
        } else {
            (IconName::WindowMaximize, maximize)
        };
        let button = |id: &'static str, icon, label: SharedString, area| {
            let is_close = matches!(area, WindowControlArea::Close);
            h_flex()
                .id(id)
                .role(gpui::Role::Button)
                .aria_label(label)
                .w(px(CONTROL))
                .h_full()
                .justify_center()
                .text_color(t.soft)
                .window_control_area(area)
                .occlude()
                .map(|this| {
                    if is_close {
                        this.hover(|this| this.bg(rgb(0xc42b1c)).text_color(gpui::white()))
                            .active(|this| this.bg(rgb(0xb3271a)).text_color(gpui::white()))
                    } else {
                        this.hover(|this| this.bg(t.hover).text_color(t.text))
                            .active(|this| this.bg(t.active))
                    }
                })
                .child(Icon::new(icon).small())
        };
        let slot = || h_flex().gap_1().occlude();
        TitleBar::new()
            .window_controls(false)
            .h(px(46.0))
            .pl_3()
            .bg(t.base)
            .border_color(gpui::transparent_black())
            .child(
                h_flex()
                    .relative()
                    .flex_1()
                    .h_full()
                    .justify_between()
                    .child(slot().children(self.left))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            // Centred in the window, not between the buttons.
                            .ml(px(200.0 + 3.0 * CONTROL))
                            .mr(px(200.0))
                            .text_center()
                            .truncate()
                            .text_color(t.soft)
                            .child(self.title),
                    )
                    .child(slot().mr_2().children(self.right)),
            )
            // Drawn last: a dialog covers the bar, and the window must stay under control.
            .child(deferred(
                h_flex()
                    .h_full()
                    .child(button(
                        "window-minimize",
                        IconName::WindowMinimize,
                        minimize,
                        WindowControlArea::Min,
                    ))
                    .child(button("window-zoom", zoom_icon, zoom_label, WindowControlArea::Max))
                    .child(button(
                        "window-close",
                        IconName::WindowClose,
                        close,
                        WindowControlArea::Close,
                    )),
            ))
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, rc::Rc};

    use gpui::{Context, Modifiers, MouseButton, Render, TestAppContext, VisualTestContext, point};

    use super::*;
    use crate::theme::{Accent, Look, Scheme, apply};

    /// A bar with one button at its left, and what a press reached.
    struct Bar {
        clicked: Rc<Cell<u32>>,
        dragged: Rc<Cell<u32>>,
    }

    impl Render for Bar {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let (clicked, dragged) = (self.clicked.clone(), self.dragged.clone());
            // Sees the same presses as the drag area: both are behind the buttons.
            div()
                .size_full()
                .on_mouse_down(MouseButton::Left, move |_, _, _| dragged.set(dragged.get() + 1))
                .child(
                    TopBar::new("Title", ["", "", "", ""].map(SharedString::from)).left(
                        div()
                            .id("button")
                            .size(px(28.0))
                            .on_click(move |_, _, _| clicked.set(clicked.get() + 1)),
                    ),
                )
        }
    }

    #[gpui::test]
    fn a_button_in_the_bar_does_not_drag_the_window(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            apply(
                &Look {
                    scheme: Scheme::Graphite,
                    accent: Accent::Neutral,
                    scale: 1.0,
                    font: "Inter".into(),
                },
                cx,
            );
        });
        let (clicked, dragged) = (Rc::<Cell<u32>>::default(), Rc::<Cell<u32>>::default());
        let bar = Bar { clicked: clicked.clone(), dragged: dragged.clone() };
        let (_, cx): (_, &mut VisualTestContext) = cx.add_window_view(|_, _| bar);

        cx.simulate_click(point(px(24.0), px(23.0)), Modifiers::default());
        assert_eq!((clicked.get(), dragged.get()), (1, 0), "the button takes the press");
        cx.simulate_click(point(px(150.0), px(23.0)), Modifiers::default());
        assert_eq!((clicked.get(), dragged.get()), (1, 1), "the rest drags the window");
    }
}
