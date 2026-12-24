use std::{fs, io::Write as _, path::PathBuf};

use bookmark_core::{Error, Result, ports::ExpenseStore, spending::Expense};

/// One JSON object per line. Lines are only ever added, so a crash costs one at most.
pub struct FileExpenseStore {
    path: PathBuf,
}

impl FileExpenseStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Whether nothing was ever recorded here.
    pub fn is_new(&self) -> bool {
        !self.path.exists()
    }
}

impl ExpenseStore for FileExpenseStore {
    fn load(&self) -> Result<Vec<Expense>> {
        let text = match fs::read(&self.path) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(Error::storage(error)),
        };
        let lines = text.lines().filter(|line| !line.trim().is_empty());
        Ok(lines
            .filter_map(|line| {
                serde_json::from_str(line)
                    .inspect_err(|error| tracing::warn!(%error, "an expense could not be read"))
                    .ok()
            })
            .collect())
    }

    fn add(&self, expenses: &[Expense]) -> Result<()> {
        let mut lines = String::new();
        for expense in expenses {
            lines.push_str(&serde_json::to_string(expense).map_err(Error::storage)?);
            lines.push('\n');
        }
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(Error::storage)?;
        }
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(Error::storage)?;
        // In one write, so requests ending together do not mix their lines.
        file.write_all(lines.as_bytes()).map_err(Error::storage)
    }
}

#[cfg(test)]
mod tests {
    use bookmark_core::{ai::Usage, id::BookId};

    use super::*;

    #[test]
    fn expenses_are_kept_and_a_broken_line_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deep").join("expenses.jsonl");
        let store = FileExpenseStore::new(&path);
        assert!(store.is_new() && store.load().unwrap().is_empty());
        let expense = Expense {
            at: "2026-12-24T09:00:00Z".parse().unwrap(),
            book: BookId::new(),
            model: Some("a/b".into()),
            usage: Usage { input_tokens: 1200, cached_tokens: 0, output_tokens: 80, cost: 0.003 },
        };
        store.add(std::slice::from_ref(&expense)).unwrap();
        fs::write(&path, fs::read_to_string(&path).unwrap() + "{ cut\n").unwrap();
        store.add(std::slice::from_ref(&expense)).unwrap();
        assert!(!store.is_new());
        assert_eq!(store.load().unwrap(), [expense.clone(), expense]);
    }

    #[test]
    fn beginning_an_empty_record_happens_once() {
        let dir = tempfile::tempdir().unwrap();
        let store = FileExpenseStore::new(dir.path().join("expenses.jsonl"));
        store.add(&[]).unwrap();
        assert!(!store.is_new());
    }
}
