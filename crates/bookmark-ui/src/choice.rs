use gpui::{
    App, AppContext as _, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, SharedString, Styled as _, Window, div, px,
};
use gpui_component::{
    IndexPath,
    searchable_list::{SearchableListItem, SearchableVec},
    select::{Select, SelectEvent, SelectState},
};

use crate::ActiveTokens as _;

/// An entry of a drop-down list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub value: SharedString,
    pub title: SharedString,
}

impl Choice {
    pub fn new(value: impl Into<SharedString>, title: impl Into<SharedString>) -> Self {
        Self { value: value.into(), title: title.into() }
    }
}

impl SearchableListItem for Choice {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.value
    }
}

pub type Choices = SearchableVec<Choice>;
pub type ChoiceState = SelectState<Choices>;
pub type ChoiceEvent = SelectEvent<Choices>;

/// State of a drop-down list with `selected` already chosen. A value missing from the
/// choices is added, so opening a list never changes a setting.
pub fn choose(
    mut choices: Vec<Choice>,
    selected: &str,
    searchable: bool,
    window: &mut Window,
    cx: &mut App,
) -> Entity<ChoiceState> {
    let row = choices.iter().position(|choice| choice.value == selected).unwrap_or_else(|| {
        choices.insert(0, Choice::new(selected.to_owned(), selected.to_owned()));
        0
    });
    cx.new(|cx| {
        let row = Some(IndexPath::default().row(row));
        SelectState::new(SearchableVec::new(choices), row, window, cx).searchable(searchable)
    })
}

/// A drop-down list. Its label is only read by screen readers.
#[derive(IntoElement)]
pub struct Dropdown {
    state: Entity<ChoiceState>,
    label: SharedString,
}

impl Dropdown {
    pub fn new(state: &Entity<ChoiceState>, label: impl Into<SharedString>) -> Self {
        Self { state: state.clone(), label: label.into() }
    }
}

impl RenderOnce for Dropdown {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens();
        div().w_full().rounded(px(8.0)).bg(t.hover).hover(|this| this.bg(t.active)).child(
            Select::new(&self.state).bg(gpui::transparent_black()).accessibility_label(self.label),
        )
    }
}
