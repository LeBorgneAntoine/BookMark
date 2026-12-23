//! Lays out and draws pages on a thread of its own, so the interface never waits for text.

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, mpsc},
};

use bookmark_typeset::{RgbaImage, Typesetter};
use futures_util::FutureExt as _;
use gpui::RenderImage;
use tokio::sync::oneshot;

type Job = Box<dyn FnOnce(&mut Typesetter) + Send>;

/// The result of work on the press, once done.
pub type Printed<T> = futures_util::future::Map<
    oneshot::Receiver<T>,
    fn(Result<T, oneshot::error::RecvError>) -> Option<T>,
>;

#[derive(Clone)]
pub struct Press {
    jobs: mpsc::Sender<Job>,
}

impl Press {
    pub fn start() -> Self {
        let (jobs, queue) = mpsc::channel::<Job>();
        let started = std::thread::Builder::new().name("press".into()).spawn(move || {
            let mut typesetter = Typesetter::new();
            for job in queue {
                let result = catch_unwind(AssertUnwindSafe(|| job(&mut typesetter)));
                if result.is_err() {
                    tracing::error!("a page could not be laid out");
                    typesetter = Typesetter::new();
                }
            }
        });
        if let Err(error) = started {
            tracing::error!(%error, "the press could not be started");
        }
        Self { jobs }
    }

    /// Queues work. The result is `None` if the work panicked.
    pub fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Typesetter) -> T + Send + 'static,
    ) -> Printed<T> {
        let (sender, result) = oneshot::channel();
        let _ = self.jobs.send(Box::new(move |typesetter| {
            let _ = sender.send(work(typesetter));
        }));
        result.map(Result::ok as fn(_) -> _)
    }
}

/// Hands an image to the graphics card's format.
pub fn texture(mut image: RgbaImage) -> Arc<RenderImage> {
    for pixel in image.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(image)]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn survives_a_job_that_panics() {
        let press = Press::start();
        assert_eq!(press.run(|_| -> u8 { panic!("expected by this test") }).await, None);
        assert_eq!(press.run(|_| 7).await, Some(7));
    }
}
