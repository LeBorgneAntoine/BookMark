//! What the AI has cost, request by request.

use jiff::{Timestamp, ToSpan as _, civil::Date, tz::TimeZone};
use serde::{Deserialize, Serialize};

use crate::{Library, Result, ai::Usage, id::BookId};

/// One paid request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Expense {
    pub at: Timestamp,
    pub book: BookId,
    /// `None` for what was spent before requests were recorded one by one.
    #[serde(default)]
    pub model: Option<String>,
    #[serde(flatten)]
    pub usage: Usage,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Tally {
    pub requests: u64,
    pub usage: Usage,
    /// The part of the cost from before requests were recorded one by one. It is not known
    /// how many there were.
    pub earlier: f64,
}

impl Tally {
    fn add(&mut self, Expense { model, usage, .. }: &Expense) {
        let (requests, earlier) = if model.is_some() { (1, 0.0) } else { (0, usage.cost) };
        self.merge(&Self { requests, usage: *usage, earlier });
    }

    pub fn is_empty(&self) -> bool {
        self.requests == 0 && self.earlier == 0.0
    }

    pub fn merge(&mut self, other: &Self) {
        let Self { requests, usage, earlier } = other;
        self.requests += requests;
        self.earlier += earlier;
        self.usage.input_tokens += usage.input_tokens;
        self.usage.cached_tokens += usage.cached_tokens;
        self.usage.output_tokens += usage.output_tokens;
        self.usage.cost += usage.cost;
    }

    pub fn average_cost(&self) -> f64 {
        if self.requests == 0 {
            0.0
        } else {
            (self.usage.cost - self.earlier) / self.requests as f64
        }
    }
}

/// Expenses added up. The lists start with what cost the most.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    pub total: Tally,
    /// The last days, today included, with those when nothing was spent.
    pub days: Vec<(Date, Tally)>,
    pub models: Vec<(Option<String>, Tally)>,
    pub books: Vec<(BookId, Tally)>,
}

impl Report {
    pub fn new(expenses: &[Expense], today: Date, zone: &TimeZone, days: usize) -> Self {
        let mut report = Self::default();
        let mut date = today;
        for _ in 0..days {
            report.days.push((date, Tally::default()));
            let Ok(before) = date.checked_sub(1.day()) else { break };
            date = before;
        }
        report.days.reverse();
        for expense in expenses {
            report.total.add(expense);
            tally(&mut report.models, &expense.model).add(expense);
            tally(&mut report.books, &expense.book).add(expense);
            let date = expense.at.to_zoned(zone.clone()).date();
            if let Some((_, day)) = report.days.iter_mut().find(|(day, _)| *day == date) {
                day.add(expense);
            }
        }
        sort(&mut report.models);
        sort(&mut report.books);
        report
    }
}

fn tally<'a, K: Clone + PartialEq>(list: &'a mut Vec<(K, Tally)>, key: &K) -> &'a mut Tally {
    let index = list.iter().position(|(other, _)| other == key).unwrap_or_else(|| {
        list.push((key.clone(), Tally::default()));
        list.len() - 1
    });
    &mut list[index].1
}

fn sort<K>(list: &mut [(K, Tally)]) {
    list.sort_by(|(_, a), (_, b)| {
        b.usage.cost.total_cmp(&a.usage.cost).then(b.requests.cmp(&a.requests))
    });
}

/// What the conversations say was spent, to begin the record of an existing library.
pub fn from_conversations(library: &Library) -> Result<Vec<Expense>> {
    let mut expenses = Vec::new();
    for book in library.books()? {
        for entry in library.conversation(&book.id)? {
            if entry.cost > 0.0 {
                let usage = Usage { cost: entry.cost, ..Usage::default() };
                expenses.push(Expense { at: entry.at, book: book.id.clone(), model: None, usage });
            }
        }
    }
    Ok(expenses)
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    fn expense(at: &str, book: &BookId, model: &str, cost: f64) -> Expense {
        Expense {
            at: at.parse().unwrap(),
            book: book.clone(),
            model: Some(model.into()),
            usage: Usage { input_tokens: 100, cached_tokens: 40, output_tokens: 10, cost },
        }
    }

    #[test]
    fn expenses_are_added_up_by_day_model_and_book() {
        let (one, two) = (BookId::new(), BookId::new());
        let expenses = [
            expense("2026-11-01T10:00:00Z", &one, "cheap", 0.5),
            expense("2026-12-23T23:30:00Z", &one, "cheap", 0.25),
            expense("2026-12-24T09:00:00Z", &two, "dear", 2.0),
        ];
        // One hour ahead: the second one happened on the 24th there.
        let zone = TimeZone::fixed(jiff::tz::offset(1));
        let report = Report::new(&expenses, date(2026, 12, 24), &zone, 3);

        assert_eq!((report.total.requests, report.total.usage.cost), (3, 2.75));
        assert_eq!(report.total.usage.input_tokens, 300);
        let days: Vec<_> = report.days.iter().map(|(d, t)| (d.day(), t.usage.cost)).collect();
        assert_eq!(days, [(22, 0.0), (23, 0.0), (24, 2.25)]);
        let models: Vec<_> =
            report.models.iter().map(|(m, t)| (m.as_deref(), t.requests)).collect();
        assert_eq!(models, [(Some("dear"), 1), (Some("cheap"), 2)]);
        assert_eq!(report.books[0].0, two);
    }

    #[test]
    fn earlier_costs_count_in_the_total_but_not_in_the_average() {
        let book = BookId::new();
        let known = expense("2026-12-24T09:00:00Z", &book, "cheap", 0.5);
        let earlier = Expense { model: None, ..expense("2026-12-23T09:00:00Z", &book, "", 7.0) };
        let report = Report::new(&[known, earlier], date(2026, 12, 24), &TimeZone::UTC, 30);
        assert_eq!((report.total.requests, report.total.usage.cost), (1, 7.5));
        assert_eq!(report.total.average_cost(), 0.5);
    }

    #[test]
    fn nothing_spent_is_not_a_division_by_zero() {
        let report = Report::new(&[], date(2026, 12, 24), &TimeZone::UTC, 30);
        assert_eq!(report.days.len(), 30);
        assert_eq!(report.total.average_cost(), 0.0);
    }
}
