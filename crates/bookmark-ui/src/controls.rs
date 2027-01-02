use std::{rc::Rc, sync::Arc};

use gpui::{
    AnimationExt as _, AnyElement, App, ClickEvent, Div, ElementId, FontWeight, Hsla,
    InteractiveElement as _, IntoElement, ParentElement, Pixels, RenderImage, RenderOnce,
    SharedString, SpringAnimation, StatefulInteractiveElement as _, Styled, Window, div, img,
    prelude::FluentBuilder as _, px, rems,
};
use gpui_component::{
    Icon, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    spinner::Spinner,
    switch::Switch,
    v_flex,
};

use crate::{ActiveTokens as _, IconName, motion};

/// Somebody's face, or their initial while there is no picture. `busy` when one is on its way.
pub fn portrait(
    initial: SharedString,
    image: Option<Arc<RenderImage>>,
    busy: bool,
    width: Pixels,
    cx: &App,
) -> Div {
    let t = cx.tokens();
    let radius = (width * 0.18).min(px(14.0));
    div()
        .flex_none()
        .size(width)
        .rounded(radius)
        .overflow_hidden()
        .bg(t.active)
        .flex()
        .items_center()
        .justify_center()
        .map(|this| match image {
            Some(image) => this
                .child(img(image).size_full().rounded(radius).when(busy, |this| this.opacity(0.4))),
            None if busy => this.child(Spinner::new().small()),
            None => this.child(
                div().text_size(width * 0.4).line_height(width).text_color(t.soft).child(initial),
            ),
        })
}

/// A quiet button with only an icon. `label` is its tooltip and its accessible name.
pub fn icon_button(
    id: impl Into<ElementId>,
    icon: IconName,
    label: impl Into<SharedString>,
) -> Button {
    let label = label.into();
    Button::new(id).ghost().icon(Icon::new(icon)).tooltip(label.clone()).accessibility_label(label)
}

/// A button that shows or hides something, and stays lit while `on`. A lit [`Button`] ignores the
/// mouse, so the answer comes from around it.
pub fn toggle_button(button: Button, on: bool) -> impl IntoElement {
    div().hover(|this| if on { this.opacity(0.7) } else { this }).child(button.selected(on))
}

/// A panel attached to a side of the window, sliding open and closed. The content keeps its
/// width while it slides, so its text never reflows.
#[derive(IntoElement)]
pub struct SidePanel {
    id: ElementId,
    open: bool,
    width: Pixels,
    right: bool,
    content: AnyElement,
}

impl SidePanel {
    pub fn left(id: impl Into<ElementId>, width: Pixels, content: impl IntoElement) -> Self {
        Self { id: id.into(), open: true, width, right: false, content: content.into_any_element() }
    }

    pub fn right(id: impl Into<ElementId>, width: Pixels, content: impl IntoElement) -> Self {
        Self { right: true, ..Self::left(id, width, content) }
    }

    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }
}

impl RenderOnce for SidePanel {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens();
        let Self { id, open, width, right, content } = self;
        let spring = SpringAnimation::new(motion::PANEL).to(if open { 1.0 } else { 0.0 });
        div().h_full().flex_none().overflow_hidden().relative().with_spring(
            id,
            spring,
            move |this, amount: f32| {
                let amount = amount.clamp(0.0, 1.0);
                if amount < 0.002 {
                    return this.w(px(0.0));
                }
                this.w(width * amount).opacity(amount).child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .w(width)
                        .map(|this| if right { this.left_0() } else { this.right_0() })
                        .bg(t.sunken)
                        .border_color(t.line)
                        .map(|this| if right { this.border_l_1() } else { this.border_r_1() })
                        .child(content),
                )
            },
        )
    }
}

type OnClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type OnPick = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// A choice between a few words, with a thumb that slides to the chosen one.
#[derive(IntoElement)]
pub struct Segmented {
    id: ElementId,
    options: Vec<SharedString>,
    selected: usize,
    width: Pixels,
    on_pick: OnPick,
}

impl Segmented {
    pub fn new(
        id: impl Into<ElementId>,
        options: impl IntoIterator<Item = impl Into<SharedString>>,
        selected: usize,
        on_pick: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        let options: Vec<_> = options.into_iter().map(Into::into).collect();
        let longest = options.iter().map(|o: &SharedString| o.chars().count()).max().unwrap_or(0);
        let width = px((longest as f32 * 7.6 + 26.0).max(56.0));
        Self { id: id.into(), options, selected, width, on_pick: Rc::new(on_pick) }
    }
}

impl RenderOnce for Segmented {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens();
        let width = self.width;
        let thumb = if t.dark { gpui::white().opacity(0.13) } else { t.raised };
        let spring = SpringAnimation::new(motion::LIVELY).to(self.selected as f32);
        h_flex()
            .id(self.id.clone())
            .relative()
            .h(px(30.0))
            .p(px(2.0))
            .rounded(px(9.0))
            .bg(t.hover)
            .child(
                div()
                    .absolute()
                    .top(px(2.0))
                    .bottom(px(2.0))
                    .w(width)
                    .rounded(px(7.0))
                    .bg(thumb)
                    .shadow_sm()
                    .with_spring((self.id.clone(), "thumb"), spring, move |this, at: f32| {
                        this.left(px(2.0) + width * at)
                    }),
            )
            .children(self.options.into_iter().enumerate().map(|(index, label)| {
                let on_pick = self.on_pick.clone();
                let selected = index == self.selected;
                h_flex()
                    .id((self.id.clone(), index.to_string()))
                    .role(gpui::Role::RadioButton)
                    .aria_label(label.clone())
                    .aria_selected(selected)
                    .aria_toggled(selected.into())
                    .tab_index(0)
                    .w(width)
                    .h_full()
                    .justify_center()
                    .rounded(px(7.0))
                    .cursor_pointer()
                    .text_size(rems(0.86))
                    .text_color(if selected { t.text } else { t.soft })
                    .hover(|this| this.text_color(t.text))
                    .focus_visible(|this| this.border_1().border_color(t.accent))
                    .on_click(move |_, window, cx| on_pick(index, window, cx))
                    .child(label)
            }))
    }
}

/// A round sample of colour that can be chosen.
#[derive(IntoElement)]
pub struct Swatch {
    id: ElementId,
    color: Hsla,
    label: SharedString,
    selected: bool,
    on_click: OnClick,
}

impl Swatch {
    pub fn new(
        id: impl Into<ElementId>,
        color: Hsla,
        label: impl Into<SharedString>,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        let on_click = Rc::new(on_click);
        Self { id: id.into(), color, label: label.into(), selected: false, on_click }
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
}

impl RenderOnce for Swatch {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens();
        let on_click = self.on_click;
        let label = self.label.clone();
        div()
            .id(self.id)
            .role(gpui::Role::RadioButton)
            .aria_label(self.label)
            .aria_selected(self.selected)
            .aria_toggled(self.selected.into())
            .tab_index(0)
            .p(px(3.0))
            .rounded_full()
            .border_2()
            .border_color(if self.selected { t.text } else { gpui::transparent_black() })
            .cursor_pointer()
            .when(!self.selected, |this| this.hover(|this| this.border_color(t.line_strong)))
            .focus_visible(|this| this.border_color(t.accent))
            .tooltip(move |window, cx| {
                gpui_component::tooltip::Tooltip::new(label.clone()).build(window, cx)
            })
            .on_click(move |event, window, cx| on_click(event, window, cx))
            .child(
                div()
                    .size(px(20.0))
                    .rounded_full()
                    .bg(self.color)
                    .border_1()
                    .border_color(t.line_strong),
            )
    }
}

/// A titled group of settings.
#[derive(IntoElement)]
pub struct Section {
    title: SharedString,
    rows: Vec<AnyElement>,
}

impl Section {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self { title: title.into(), rows: Vec::new() }
    }
}

impl ParentElement for Section {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.rows.extend(elements);
    }
}

impl RenderOnce for Section {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens();
        v_flex().w_full().gap_2().child(caption(self.title, cx).pl_1()).child(
            v_flex()
                .w_full()
                .rounded(px(12.0))
                .bg(t.raised.opacity(if t.dark { 0.6 } else { 1.0 }))
                .border_1()
                .border_color(t.line)
                .children(self.rows.into_iter().enumerate().map(|(index, row)| {
                    div()
                        .w_full()
                        .px_4()
                        .py_3()
                        .when(index > 0, |this| this.border_t_1().border_color(t.line))
                        .child(row)
                })),
        )
    }
}

/// One setting: what it is on the left, its control on the right.
#[derive(IntoElement)]
pub struct Row {
    title: SharedString,
    hint: Option<SharedString>,
    stacked: bool,
    control: Vec<AnyElement>,
}

impl Row {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self { title: title.into(), hint: None, stacked: false, control: Vec::new() }
    }

    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// Puts the control under the title, at full width.
    pub fn stacked(mut self) -> Self {
        self.stacked = true;
        self
    }
}

impl ParentElement for Row {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.control.extend(elements);
    }
}

impl RenderOnce for Row {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens();
        let text = v_flex().min_w_0().gap(px(2.0)).child(self.title).children(
            self.hint.map(|hint| div().text_size(rems(0.86)).text_color(t.soft).child(hint)),
        );
        if self.stacked {
            v_flex().w_full().gap_2().child(text).children(self.control)
        } else {
            h_flex()
                .w_full()
                .min_h(px(30.0))
                .gap_6()
                .justify_between()
                .child(text.flex_1())
                .child(h_flex().flex_none().gap_2().children(self.control))
        }
    }
}

/// Small text above a group.
pub fn caption(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_size(rems(0.8))
        .font_weight(FontWeight::MEDIUM)
        .text_color(cx.tokens().faint)
        .child(text.into())
}

/// A few words about something, next to its name. `icon` makes it stand out.
pub fn badge(text: impl Into<SharedString>, icon: Option<IconName>, cx: &App) -> Div {
    let t = cx.tokens();
    let (ground, ink) =
        if icon.is_some() { (t.accent.opacity(0.18), t.text) } else { (t.active, t.soft) };
    h_flex()
        .max_w_full()
        .items_start()
        .gap_1()
        .px(px(7.0))
        .py(px(2.0))
        .rounded(px(7.0))
        .bg(ground)
        .text_color(ink)
        .text_size(rems(0.78))
        .line_height(rems(1.05))
        .children(icon.map(|icon| {
            div()
                .flex_none()
                .pt(px(1.5))
                .child(Icon::new(icon).size(rems(0.78)).text_color(t.accent))
        }))
        .child(div().min_w_0().child(text.into()))
}

/// Says that a place is empty and what to do about it.
pub fn empty_state(
    icon: IconName,
    title: impl Into<SharedString>,
    hint: impl Into<SharedString>,
    cx: &App,
) -> Div {
    let t = cx.tokens();
    v_flex()
        .items_center()
        .gap_2()
        .px_6()
        .text_center()
        .child(Icon::new(icon).large().text_color(t.faint).mb_1())
        .child(div().font_weight(FontWeight::MEDIUM).child(title.into()))
        .child(div().text_size(rems(0.9)).text_color(t.soft).child(hint.into()))
}

type ChangeHandler = Box<dyn Fn(bool, &mut Window, &mut App)>;

/// An on/off switch. Its label is only read by screen readers.
#[derive(IntoElement)]
pub struct Toggle {
    id: ElementId,
    label: SharedString,
    checked: bool,
    on_change: ChangeHandler,
}

impl Toggle {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        checked: bool,
        on_change: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self { id: id.into(), label: label.into(), checked, on_change: Box::new(on_change) }
    }
}

impl RenderOnce for Toggle {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens();
        let on_change = self.on_change;
        // A halo answers the mouse, whatever the colour of the track.
        div().p(px(4.0)).m(px(-4.0)).rounded_full().hover(|this| this.bg(t.active)).child(
            Switch::new(self.id)
                .checked(self.checked)
                .accessibility_label(self.label)
                .on_change(move |checked, window, cx| on_change(*checked, window, cx)),
        )
    }
}
