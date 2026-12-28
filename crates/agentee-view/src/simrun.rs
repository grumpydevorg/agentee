use crate::task::{Step, Task};
use agentee_core::project::Project;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

struct Run {
    task: Task<Result<(), String>>,
    cancel: Arc<AtomicBool>,
    started: Instant,
}

#[derive(Default)]
pub struct Runs {
    running: HashMap<String, Run>,
    failed: HashMap<String, String>,
}

impl Runs {
    pub fn start(&mut self, ctx: &egui::Context, project: &Project, name: &str) {
        self.failed.remove(name);
        let cancel = Arc::new(AtomicBool::new(false));
        let (p, sim, flag) = (project.clone(), name.to_string(), cancel.clone());
        let task = Task::spawn(ctx, move || {
            agentee_sim::runner::with_cancel(flag, || {
                agentee_sim::runner::run(&p, &sim, false, &mut |_, _, _| {}).map(|_| ())
            })
        });
        self.running.insert(name.to_string(), Run { task, cancel, started: Instant::now() });
    }

    pub fn stop(&mut self, name: &str, pid: Option<u32>) {
        if let Some(run) = self.running.get(name) {
            run.cancel.store(true, Ordering::Relaxed);
            return;
        }
        #[cfg(unix)]
        if let Some(pid) = pid.filter(|p| *p != std::process::id()) {
            let _ = std::process::Command::new("kill").arg(pid.to_string()).status();
        }
        #[cfg(not(unix))]
        let _ = pid;
    }

    pub fn poll(&mut self) {
        for (name, run) in std::mem::take(&mut self.running) {
            let stopped = run.cancel.load(Ordering::Relaxed);
            match run.task.poll() {
                Step::Running(task) => {
                    self.running.insert(name, Run { task, ..run });
                }
                Step::Done(Err(e)) if !stopped => {
                    self.failed.insert(name, e);
                }
                Step::Done(_) => {}
                Step::Died => {
                    self.failed.insert(name, "the run crashed".into());
                }
            }
        }
    }

    pub fn starting(&self, name: &str) -> bool {
        self.running.contains_key(name)
    }

    pub fn elapsed(&self, name: &str) -> Option<Duration> {
        self.running.get(name).map(|r| r.started.elapsed())
    }

    pub fn any(&self) -> bool {
        !self.running.is_empty()
    }

    pub fn failure(&self, name: &str) -> Option<&str> {
        self.failed.get(name).map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task::testing::{crash, until};

    #[test]
    fn a_crashed_run_is_a_failed_one() {
        let ctx = egui::Context::default();
        let mut runs = Runs::default();
        let (cancel, started) = (Arc::new(AtomicBool::new(false)), Instant::now());
        runs.running.insert("s".into(), Run { task: crash(&ctx), cancel, started });
        until(|| {
            runs.poll();
            !runs.any()
        });
        assert_eq!(runs.failure("s"), Some("the run crashed"));
    }
}
