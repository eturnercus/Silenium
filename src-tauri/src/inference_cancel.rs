use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Флаги остановки. Идентификаторы вида `задача:агент` вложены в `задача`:
/// остановка задачи останавливает и всех её агентов.
#[derive(Default)]
pub struct CancelRegistry {
    flags: Mutex<HashMap<String, Arc<AtomicBool>>>,
}

impl CancelRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn begin(&self, id: &str) -> Arc<AtomicBool> {
        let flag = Arc::new(AtomicBool::new(false));
        self.flags.lock().insert(id.to_string(), Arc::clone(&flag));
        flag
    }

    pub fn is_cancelled(&self, id: &str) -> bool {
        self.flags
            .lock()
            .get(id)
            .is_some_and(|f| f.load(Ordering::SeqCst))
    }

    pub fn cancel(&self, id: &str) {
        let children = format!("{id}:");
        for (key, flag) in self.flags.lock().iter() {
            if key == id || key.starts_with(&children) {
                flag.store(true, Ordering::SeqCst);
            }
        }
    }

    /// Снимает флаг, только если его не заменил более новый запуск с тем же идентификатором.
    pub fn finish(&self, id: &str, flag: &Arc<AtomicBool>) {
        let mut flags = self.flags.lock();
        if flags.get(id).is_some_and(|f| Arc::ptr_eq(f, flag)) {
            flags.remove(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelling_task_cancels_its_agents_only() {
        let r = CancelRegistry::new();
        let task = r.begin("t1");
        let agent = r.begin("t1:a");
        let other = r.begin("t10:a");
        r.cancel("t1");
        assert!(task.load(Ordering::SeqCst) && agent.load(Ordering::SeqCst));
        assert!(!other.load(Ordering::SeqCst));
    }

    #[test]
    fn finishing_old_run_keeps_new_flag() {
        let r = CancelRegistry::new();
        let old = r.begin("c");
        let new = r.begin("c");
        r.finish("c", &old);
        r.cancel("c");
        assert!(new.load(Ordering::SeqCst));
    }
}
