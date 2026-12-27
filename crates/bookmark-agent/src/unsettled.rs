//! Answers that were interrupted, and may be billed all the same.
//!
//! What a request costs comes with its last words. When the author stops it, or the connection
//! breaks, the provider may still bill part of it or all of it: the amount is asked for later.

use std::{sync::Arc, time::Duration};

use bookmark_core::{ai::TextModel, id::BookId, ports::ExpenseStore, spending::Expense};

/// Some providers finish an answer nobody waits for, and only then is its cost known.
const DELAYS: [Duration; 4] = [
    Duration::from_secs(4),
    Duration::from_secs(15),
    Duration::from_secs(60),
    Duration::from_secs(180),
];

/// A request that has begun. Unless it is settled, its cost is looked up once it is dropped.
pub struct Unsettled {
    pub text: Arc<dyn TextModel>,
    pub expenses: Arc<dyn ExpenseStore>,
    pub book: BookId,
    pub model: String,
    /// What the provider calls it. `None` until it answers: nothing is billed before.
    pub id: Option<String>,
}

impl Unsettled {
    /// The cost came with the answer.
    pub fn settle(mut self) {
        self.id = None;
    }
}

impl Drop for Unsettled {
    fn drop(&mut self) {
        let Some(id) = self.id.take() else { return };
        let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
        let (text, expenses) = (self.text.clone(), self.expenses.clone());
        let (book, model) = (self.book.clone(), std::mem::take(&mut self.model));
        runtime.spawn(async move {
            for delay in DELAYS {
                tokio::time::sleep(delay).await;
                match text.spent(&id).await {
                    Ok(Some(usage)) => {
                        let at = jiff::Timestamp::now();
                        let expense = Expense { at, book, model: Some(model), usage };
                        if let Err(error) = expenses.add(&[expense]) {
                            tracing::error!(%error, "an expense could not be recorded");
                        }
                        return;
                    }
                    Ok(None) => {}
                    Err(error) => tracing::warn!(%error, "a cost could not be looked up"),
                }
            }
            tracing::warn!("the cost of an interrupted answer is not known");
        });
    }
}
