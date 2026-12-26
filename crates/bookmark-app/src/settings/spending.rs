//! What the AI has cost: on the account, then in this application.

use std::collections::HashMap;

use bookmark_core::{
    Error, Result,
    ai::{ApiKeyInfo, ModelInfo},
    id::BookId,
    spending::{Report, Tally},
};
use bookmark_ui::{ActiveTokens as _, Bar, Bars, IconName, Row, Section, figure, meter};
use gpui::{
    AnyElement, AppContext as _, Context, IntoElement, ParentElement as _, SharedString,
    Styled as _, Window, div, prelude::FluentBuilder as _, px, rems,
};
use gpui_component::{Icon, Sizable as _, button::Button, h_flex, v_flex};
use jiff::{Zoned, civil::Date};

use super::{KeyState, Models, SettingsView, prices};
use crate::{
    i18n::{describe, dollars, number},
    preferences::settings,
    services::{Services, services},
    tr,
};

const CREDITS_PAGE: &str = "https://openrouter.ai/settings/credits";
const ACTIVITY_PAGE: &str = "https://openrouter.ai/activity";
const DAYS: usize = 30;

/// The expenses recorded on this computer.
pub(super) struct Spent {
    report: Report,
    /// By title, or `None` for the books that are gone.
    books: Vec<(Option<String>, Tally)>,
}

impl Spent {
    fn read(services: &Services) -> Result<Self> {
        let now = Zoned::now();
        let expenses = services.expenses.load()?;
        let report = Report::new(&expenses, now.date(), now.time_zone(), DAYS);
        let titles = services.library.books()?.into_iter().map(|book| (book.id, book.title));
        let books = by_title(&report, &titles.collect());
        Ok(Self { report, books })
    }
}

/// Books that were deleted share one line, the last.
fn by_title(report: &Report, titles: &HashMap<BookId, String>) -> Vec<(Option<String>, Tally)> {
    let mut gone = Tally::default();
    let mut books = Vec::new();
    for (id, tally) in &report.books {
        match titles.get(id) {
            Some(title) => books.push((Some(title.clone()), *tally)),
            None => gone.merge(tally),
        }
    }
    if !gone.is_empty() {
        books.push((None, gone));
    }
    books
}

fn day_name(date: Date) -> SharedString {
    let months = tr!("spending.months");
    let month = months.split(' ').nth(date.month() as usize - 1).unwrap_or_default();
    tr!("spending.day", day = date.day(), month = month)
}

fn requests(count: u64) -> SharedString {
    match count {
        1 => tr!("spending.one_request"),
        _ => tr!("spending.many_requests", count = number(count)),
    }
}

fn details(tally: &Tally) -> SharedString {
    if tally.requests == 0 {
        return tr!("spending.earlier_hint");
    }
    tr!(
        "spending.details",
        requests = requests(tally.requests),
        input = number(tally.usage.input_tokens),
        output = number(tally.usage.output_tokens),
        average = dollars(tally.average_cost())
    )
}

impl SettingsView {
    /// Adds up the expenses again.
    pub(super) fn load_spending(&mut self, cx: &mut Context<Self>) {
        let services = services(cx);
        let read = cx.background_spawn(async move { Spent::read(&services) });
        cx.spawn(async move |this, cx| {
            let spent = read.await;
            let _ = this.update(cx, |this, cx| {
                match spent {
                    Ok(spent) => this.spent = Some(spent),
                    Err(error) => tracing::warn!(%error, "the expenses could not be read"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn known_model(&self, id: &str) -> Option<&ModelInfo> {
        [&self.text_models, &self.image_models].into_iter().find_map(|models| match models {
            Models::Ready(models) => models.iter().find(|model| model.id == id),
            _ => None,
        })
    }

    pub(super) fn spending(&self, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .gap_6()
            .child(self.account(cx))
            .children(self.spent.as_ref().map(|spent| self.recorded(spent, cx)))
            .child(self.current_prices(cx))
            .into_any_element()
    }

    fn account(&self, cx: &mut Context<Self>) -> Section {
        let buttons = h_flex()
            .flex_wrap()
            .gap_2()
            .child(
                Button::new("refresh-spending")
                    .small()
                    .icon(Icon::new(IconName::RefreshCw))
                    .label(tr!("spending.refresh"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.check_key(window, cx);
                        this.load_spending(cx);
                        cx.notify();
                    })),
            )
            .child(
                Button::new("add-credits")
                    .small()
                    .icon(Icon::new(IconName::ExternalLink))
                    .label(tr!("spending.add_credits"))
                    .on_click(|_, _, cx| cx.open_url(CREDITS_PAGE)),
            )
            .child(
                Button::new("activity")
                    .small()
                    .icon(Icon::new(IconName::ExternalLink))
                    .label(tr!("spending.activity"))
                    .on_click(|_, _, cx| cx.open_url(ACTIVITY_PAGE)),
            );
        let section = Section::new(tr!("ai.account"));
        let say = |text: SharedString| div().text_color(cx.tokens().soft).child(text);
        match &self.key_state {
            KeyState::Valid(info) => section
                .child(self.account_figures(info, cx))
                .children(limit(info))
                .children(info.free_requests.map(|(used, most)| {
                    Row::new(tr!("spending.free")).hint(tr!("spending.free_hint")).child(tr!(
                        "spending.free_used",
                        used = number(used),
                        most = number(most)
                    ))
                })),
            KeyState::Unknown | KeyState::Checking => section.child(say(tr!("ai.checking"))),
            KeyState::Missing => section.child(say(tr!("ai.no_key"))),
            KeyState::Problem(error) => section.child(say(describe(error))),
        }
        .child(buttons)
    }

    fn account_figures(&self, info: &ApiKeyInfo, cx: &mut Context<Self>) -> impl IntoElement {
        let left = self.credits.map(|credits| {
            // What is owed is not an amount of nothing.
            let left = credits.left();
            let text = if left < 0.0 { format!("−{}", dollars(-left)) } else { dollars(left) };
            figure(tr!("spending.balance"), text, cx)
        });
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .flex_wrap()
                    .items_start()
                    .gap_x_6()
                    .gap_y_3()
                    .children(left)
                    .child(figure(tr!("spending.today"), dollars(info.usage_daily), cx))
                    .child(figure(tr!("spending.week"), dollars(info.usage_weekly), cx))
                    .child(figure(tr!("spending.month"), dollars(info.usage_monthly), cx))
                    .child(figure(tr!("spending.key_total"), dollars(info.usage), cx)),
            )
            .child(note(tr!("spending.account_hint"), cx))
    }

    /// What BookMark noted itself. OpenRouter only tells it to keys that manage others.
    fn recorded(&self, spent: &Spent, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let total = &spent.report.total;
        let summary = Section::new(tr!("spending.here"));
        if total.is_empty() {
            return summary.child(note(tr!("spending.nothing"), cx)).into_any_element();
        }
        let days = &spent.report.days;
        let recent: f64 = days.iter().map(|(_, tally)| tally.usage.cost).sum();
        let figures = v_flex()
            .gap_3()
            .child(
                h_flex()
                    .flex_wrap()
                    .items_start()
                    .gap_x_6()
                    .gap_y_3()
                    .child(figure(tr!("spending.total"), dollars(total.usage.cost), cx))
                    .child(figure(tr!("spending.requests"), number(total.requests), cx))
                    .child(figure(tr!("spending.average"), dollars(total.average_cost()), cx))
                    .child(figure(tr!("spending.read"), number(total.usage.input_tokens), cx))
                    .child(figure(tr!("spending.written"), number(total.usage.output_tokens), cx)),
            )
            .child(note(tr!("spending.here_hint"), cx));
        let highest = days.iter().map(|(_, tally)| tally.usage.cost).fold(0.0, f64::max);
        let chart = (highest > 0.0).then(|| {
            let bars = days.iter().map(|(date, tally)| Bar {
                value: tally.usage.cost,
                label: tr!(
                    "spending.on_day",
                    day = day_name(*date),
                    amount = dollars(tally.usage.cost),
                    requests = requests(tally.requests)
                ),
            });
            let end = |day: Option<&(Date, Tally)>| {
                day.map(|(date, _)| day_name(*date)).unwrap_or_default()
            };
            Row::new(tr!("spending.last_days", amount = dollars(recent))).stacked().child(
                Bars::new(
                    bars.collect(),
                    tr!("spending.highest", amount = dollars(highest)),
                    end(days.first()),
                    end(days.last()),
                ),
            )
        });
        let share = |tally: &Tally| {
            if total.usage.cost > 0.0 { (tally.usage.cost / total.usage.cost) as f32 } else { 0.0 }
        };
        let models = spent.report.models.iter().map(|(id, tally)| {
            let title = match id {
                Some(id) => self.known_model(id).map_or(id, |model| &model.name).clone().into(),
                None => tr!("spending.earlier"),
            };
            line(title, details(tally), tally, share(tally), cx).into_any_element()
        });
        let models: Vec<_> = models.collect();
        let books = spent.books.iter().map(|(title, tally)| {
            let title = title.clone().map_or_else(|| tr!("spending.deleted"), Into::into);
            line(title, details(tally), tally, share(tally), cx).into_any_element()
        });
        let books: Vec<_> = books.collect();
        v_flex()
            .gap_6()
            .child(summary.child(figures).children(chart))
            .child(Section::new(tr!("spending.models")).children(models))
            .child(Section::new(tr!("spending.books")).children(books))
            .into_any_element()
    }

    fn current_prices(&self, cx: &mut Context<Self>) -> Section {
        let ai = &settings(cx).ai;
        let row = |job: SharedString, key: &'static str, id: &str| {
            let model = self.known_model(id);
            let name = model.map_or(id, |model| &model.name);
            let mut hint = model.map_or_else(
                || super::ai::missing_price(&self.text_models),
                |model| prices::sentence(model.price),
            );
            if let Some(length) = model.and_then(|model| model.context_length) {
                hint =
                    format!("{hint}\n{}", tr!("spending.context", tokens = number(length))).into();
            }
            let page = format!("https://openrouter.ai/{id}");
            Row::new(format!("{job} · {name}")).hint(hint).child(
                Button::new(key)
                    .small()
                    .icon(Icon::new(IconName::ExternalLink))
                    .label(tr!("spending.model_page"))
                    .on_click(move |_, _, cx| cx.open_url(&page)),
            )
        };
        Section::new(tr!("spending.prices"))
            .child(row(tr!("ai.text_model"), "text-model-page", &ai.text_model))
            .when(ai.second_reader && ai.reader() != ai.text_model, |this| {
                this.child(row(tr!("ai.reader_model"), "reader-model-page", ai.reader()))
            })
            .child(row(tr!("ai.image_model"), "image-model-page", &ai.image_model))
    }

    /// Asks what is left on the account. Without an answer, the page simply does not say.
    pub(super) fn load_credits(&mut self, cx: &mut Context<Self>) {
        let services = services(cx);
        let worker = services.clone();
        let asked = services.spawn(async move {
            let key = worker.secrets.api_key()?.ok_or(Error::MissingApiKey)?;
            worker.openrouter.credits(&key).await
        });
        cx.spawn(async move |this, cx| {
            let Ok(answer) = asked.await else { return };
            let credits =
                answer.inspect_err(|error| tracing::warn!(%error, "no credits to show")).ok();
            let _ = this.update(cx, |this, cx| {
                this.credits = credits;
                cx.notify();
            });
        })
        .detach();
    }
}

fn limit(info: &ApiKeyInfo) -> Option<Row> {
    let (limit, left) = (info.limit?, info.limit_remaining?);
    let hint = match info.limit_reset.as_deref() {
        Some("daily") => tr!("spending.reset_daily"),
        Some("weekly") => tr!("spending.reset_weekly"),
        Some("monthly") => tr!("spending.reset_monthly"),
        _ => tr!("spending.reset_never"),
    };
    let text = tr!("spending.limit_left", left = dollars(left), limit = dollars(limit));
    Some(Row::new(tr!("spending.limit")).hint(hint).child(text))
}

fn note(text: SharedString, cx: &gpui::App) -> gpui::Div {
    div().text_size(rems(0.86)).text_color(cx.tokens().soft).child(text)
}

/// A name, what is known of it, its cost, and its part of the whole.
fn line(
    title: SharedString,
    about: SharedString,
    tally: &Tally,
    share: f32,
    cx: &gpui::App,
) -> impl IntoElement + use<> {
    v_flex()
        .w_full()
        .gap(px(6.0))
        .child(
            h_flex()
                .w_full()
                .gap_4()
                .items_start()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().child(title))
                        .child(note(about, cx)),
                )
                .child(div().flex_none().child(dollars(tally.usage.cost))),
        )
        .child(meter(share, cx))
}

#[cfg(test)]
mod tests {
    use bookmark_core::ai::Usage;

    use super::*;

    #[test]
    fn deleted_books_share_the_last_line() {
        let tally =
            |cost| Tally { requests: 1, usage: Usage { cost, ..Usage::default() }, earlier: 0.0 };
        let (kept, gone, lost) = (BookId::new(), BookId::new(), BookId::new());
        let report = Report {
            books: vec![(gone, tally(3.0)), (kept.clone(), tally(2.0)), (lost, tally(1.0))],
            ..Report::default()
        };
        let titles = HashMap::from([(kept, "The Lamp".to_owned())]);
        let books = by_title(&report, &titles);
        let costs: Vec<_> = books.iter().map(|(t, y)| (t.as_deref(), y.usage.cost)).collect();
        assert_eq!(costs, [(Some("The Lamp"), 2.0), (None, 4.0)]);
        assert_eq!(books[1].1.requests, 2);
    }
}
