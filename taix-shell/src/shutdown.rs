use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

#[derive(Clone)]
pub struct Shutdown {
    flag: Arc<AtomicBool>,
    wakeup: Arc<(Mutex<()>, Condvar)>,
    /// 全局退出传播到子循环；插件单停只 request 自己的实例
    parent: Option<Box<Shutdown>>,
}

impl Default for Shutdown {
    fn default() -> Self {
        Self {
            flag: Arc::new(AtomicBool::new(false)),
            wakeup: Arc::new((Mutex::new(()), Condvar::new())),
            parent: None,
        }
    }
}

impl Shutdown {
    pub fn new() -> Self {
        Self::default()
    }

    /// 父 request 时子自动 requested，反之不影响父
    pub fn child(&self) -> Self {
        Self {
            flag: Arc::new(AtomicBool::new(false)),
            wakeup: self.wakeup.clone(),
            parent: Some(Box::new(self.clone())),
        }
    }

    pub fn request(&self) {
        self.flag.store(true, Ordering::Release);
        let (lock, cvar) = &*self.wakeup;
        let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        drop(guard);
        cvar.notify_all();
    }

    pub fn is_requested(&self) -> bool {
        self.flag.load(Ordering::Acquire)
            || self.parent.as_ref().is_some_and(|p| p.is_requested())
    }

    pub fn wait_for(&self, total: Duration) -> bool {
        let deadline = std::time::Instant::now() + total;
        let (lock, cvar) = &*self.wakeup;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if self.is_requested() {
                return false;
            }
            let now = std::time::Instant::now();
            if now >= deadline {
                return true;
            }
            let (next, _) = cvar
                .wait_timeout(guard, deadline - now)
                .unwrap_or_else(|e| e.into_inner());
            guard = next;
        }
    }

    pub fn wait(&self) {
        let (lock, cvar) = &*self.wakeup;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        while !self.is_requested() {
            guard = cvar.wait(guard).unwrap_or_else(|e| e.into_inner());
        }
    }
}
