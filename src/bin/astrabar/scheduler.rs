//! 主进程统一调度器：一处登记周期任务，一个线程按到点时间派发，任务体各跑工作线程。
//! 高频 UI 动画仍走 Win32 定时器；这里只管 2s 及以上的数据/后台任务。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

type Job = Arc<Mutex<Box<dyn FnMut() + Send + 'static>>>;

struct Task {
    name: &'static str,
    interval: Duration,
    next: Instant,
    running: Arc<AtomicBool>,
    job: Job,
}

impl Task {
    fn due(&self, now: Instant) -> bool {
        now >= self.next && !self.running.load(Ordering::Acquire)
    }
}

/// 任务体的防重入标记：任务 panic 也能复位，不会永久占住槽位。
struct RunningGuard(Arc<AtomicBool>);

impl Drop for RunningGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

pub struct Scheduler {
    tasks: Option<Vec<Task>>,
    stop: Arc<AtomicBool>,
    wakes: Arc<Mutex<Vec<String>>>,
    handle: Option<JoinHandle<()>>,
}

impl Scheduler {
    pub fn new() -> Self {
        Self {
            tasks: Some(Vec::new()),
            stop: Arc::new(AtomicBool::new(false)),
            wakes: Arc::new(Mutex::new(Vec::new())),
            handle: None,
        }
    }

    /// first 是首次执行前的等待；Duration::ZERO 表示 start 后立刻跑一次。
    pub fn register<F>(
        &mut self,
        name: &'static str,
        interval: Duration,
        first: Duration,
        job: F,
    ) where
        F: FnMut() + Send + 'static,
    {
        self.tasks
            .as_mut()
            .expect("register 必须在 start 之前")
            .push(Task {
                name,
                interval,
                next: Instant::now() + first,
                running: Arc::new(AtomicBool::new(false)),
                job: Arc::new(Mutex::new(Box::new(job))),
            });
    }

    pub fn start(&mut self) {
        let tasks = self.tasks.take().unwrap_or_default();
        let stop = self.stop.clone();
        let wakes = self.wakes.clone();
        self.handle = Some(
            thread::Builder::new()
                .name("scheduler".into())
                .spawn(move || dispatch(tasks, stop, wakes))
                .expect("spawn scheduler"),
        );
    }

    /// 让指定任务提前到下一轮巡检执行（配置写盘后不必等满一个周期）。
    pub fn wake(&self, name: &'static str) {
        if let Ok(mut q) = self.wakes.lock() {
            q.push(name.to_string());
        }
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn dispatch(mut tasks: Vec<Task>, stop: Arc<AtomicBool>, wakes: Arc<Mutex<Vec<String>>>) {
    let mut requested = Vec::new();
    loop {
        if stop.load(Ordering::Acquire) {
            return;
        }
        {
            if let Ok(mut q) = wakes.lock() {
                requested.append(&mut q);
            }
        }
        let now = Instant::now();
        for name in requested.drain(..) {
            if let Some(task) = tasks.iter_mut().find(|t| t.name == name) {
                task.next = now;
            }
        }
        for task in &mut tasks {
            if !task.due(now) {
                continue;
            }
            // 下次执行按到点时间推进，不按完成时间；慢任务靠 running 标记防重入。
            task.next = now + task.interval;
            task.running.store(true, Ordering::Release);
            let job = task.job.clone();
            let flag = task.running.clone();
            let name = task.name;
            let _ = thread::Builder::new()
                .name(format!("sched-{name}"))
                .spawn(move || {
                    let _guard = RunningGuard(flag);
                    if let Ok(mut job) = job.lock() {
                        job();
                    }
                });
        }
        thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_delay_controls_first_run() {
        let mut scheduler = Scheduler::new();
        scheduler.register("later", Duration::from_secs(2), Duration::from_secs(2), || {});
        let task = &scheduler.tasks.as_ref().unwrap()[0];
        assert!(!task.due(Instant::now()));
        assert!(task.due(Instant::now() + Duration::from_secs(3)));
    }

    #[test]
    fn running_task_is_not_dispatched_again() {
        let flag = Arc::new(AtomicBool::new(true));
        let task = Task {
            name: "busy",
            interval: Duration::from_secs(1),
            next: Instant::now(),
            running: flag.clone(),
            job: Arc::new(Mutex::new(Box::new(|| {}))),
        };
        assert!(!task.due(Instant::now()));
        flag.store(false, Ordering::Release);
        assert!(task.due(Instant::now()));
    }

    #[test]
    fn guard_resets_running_flag_on_drop() {
        let flag = Arc::new(AtomicBool::new(true));
        {
            let _guard = RunningGuard(flag.clone());
        }
        assert!(!flag.load(Ordering::Acquire));
    }
}
