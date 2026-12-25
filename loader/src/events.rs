//! 轻量事件总线（优先级 + 注册序），对应 Fabric 的 `Event` / NeoForge 的 `EventBus`。

use std::any::Any;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

pub type ListenerId = u64;

type Handler = Box<dyn Fn(&mut dyn Any) + Send + Sync>;

struct Entry {
    priority: i32,
    id: ListenerId,
    handler: Handler,
}

#[derive(Default)]
pub struct EventBus {
    handlers: Mutex<HashMap<String, Vec<Entry>>>,
    next_id: AtomicU64,
}

impl EventBus {
    pub fn new() -> Self {
        Self::default()
    }

    /// 订阅事件 `event`（类型由第一次 `emit` 时 `payload` 的实际类型决定）。
    /// 同一事件上 priority 大的先调用，相同 priority 按注册顺序。
    pub fn on<F>(&self, event: &str, priority: i32, handler: F) -> ListenerId
    where
        F: Fn(&mut dyn Any) + Send + Sync + 'static,
    {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let mut guard = self.handlers.lock().unwrap_or_else(|e| e.into_inner());
        guard.entry(event.to_string()).or_default().push(Entry {
            priority,
            id,
            handler: Box::new(handler),
        });
        id
    }

    pub fn off(&self, event: &str, id: ListenerId) -> bool {
        let mut guard = self.handlers.lock().unwrap_or_else(|e| e.into_inner());
        let Some(list) = guard.get_mut(event) else {
            return false;
        };
        let before = list.len();
        list.retain(|e| e.id != id);
        list.len() != before
    }

    /// 派发给该事件的所有监听者，返回调用次数。监听者拿到的 `payload` 若类型不符会被跳过
    /// （`downcast_mut` 失败即跳过，视为“别的事件的监听者”）。
    pub fn emit<T: 'static>(&self, event: &str, payload: &mut T) -> usize {
        let guard = self.handlers.lock().unwrap_or_else(|e| e.into_inner());
        let Some(list) = guard.get(event) else {
            return 0;
        };
        let mut idx: Vec<usize> = (0..list.len()).collect();
        idx.sort_by(|&a, &b| {
            list[b]
                .priority
                .cmp(&list[a].priority)
                .then(list[a].id.cmp(&list[b].id))
        });
        let mut called = 0;
        let any: &mut dyn Any = payload;
        for i in idx {
            (list[i].handler)(any);
            called += 1;
        }
        called
    }

    pub fn listener_count(&self, event: &str) -> usize {
        let guard = self.handlers.lock().unwrap_or_else(|e| e.into_inner());
        guard.get(event).map_or(0, |l| l.len())
    }
}
