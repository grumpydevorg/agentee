use std::sync::mpsc;

/// Work on another thread. Polling consumes it and hands it back only while it still runs, so a
/// finished or crashed task cannot be kept and shown as busy.
pub struct Task<T>(mpsc::Receiver<T>);

pub enum Step<T> {
    Running(Task<T>),
    Done(T),
    Died,
}

struct Wake(egui::Context);

impl Drop for Wake {
    fn drop(&mut self) {
        self.0.request_repaint();
    }
}

impl<T: Send + 'static> Task<T> {
    pub fn spawn(ctx: &egui::Context, work: impl FnOnce() -> T + Send + 'static) -> Task<T> {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            // Locals drop in reverse, also when `work` panics: the channel closes first, then the
            // window wakes and sees it closed.
            let _wake = Wake(ctx);
            let tx = tx;
            let _ = tx.send(work());
        });
        Task(rx)
    }

    #[must_use]
    pub fn poll(self) -> Step<T> {
        match self.0.try_recv() {
            Ok(v) => Step::Done(v),
            Err(mpsc::TryRecvError::Empty) => Step::Running(self),
            Err(mpsc::TryRecvError::Disconnected) => Step::Died,
        }
    }
}

pub fn died(what: &str) -> String {
    format!("the {what} crashed and changed nothing")
}

#[cfg(test)]
pub mod testing {
    use super::Task;
    use std::time::{Duration, Instant};

    pub fn crash<T: Send + 'static>(ctx: &egui::Context) -> Task<T> {
        Task::spawn(ctx, || panic!("a crash the test asked for"))
    }

    pub fn until(mut settled: impl FnMut() -> bool) {
        let t = Instant::now();
        while !settled() {
            assert!(t.elapsed() < Duration::from_secs(20), "the job never settled");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}
