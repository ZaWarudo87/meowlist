use std::collections::LinkedList;
use std::sync::{Arc, Mutex};

use super::ConcurrentLL;

#[derive(Clone)]
pub struct StdLL {
    ll: Arc<Mutex<LinkedList<(u64, u64)>>>,
}

impl StdLL {
    pub fn new() -> Self {
        Self {ll: Arc::new(Mutex::new(LinkedList::new()))}
    }
}

impl ConcurrentLL for StdLL {
    fn insert(&self, k: u64, v: u64) -> bool {
        let mut ll = self.ll.lock().unwrap();
        ll.push_front((k, v));
        true
    }

    fn update(&self, k: u64, v: u64) -> bool {
        let mut ll = self.ll.lock().unwrap();
        if let Some((_, val)) = ll.iter_mut().find(|(i, _)| *i == k) {
            *val = v;
            true
        } else {
            false
        }
    }

    fn search(&self, k: u64) -> bool {
        let ll = self.ll.lock().unwrap();
        ll.iter().any(|(i, _)| *i == k)
    }

    fn delete(&self, k: u64) -> bool {
        let mut ll = self.ll.lock().unwrap();
        if let Some(pos) = ll.iter().position(|(i, _)| *i == k) {
            let mut idx = ll.split_off(pos);
            idx.pop_front();
            ll.append(&mut idx);
            true
        } else {
            false
        }
    }

    fn name(&self) -> &'static str {
        "Std-LinkedList-Mutex (baseline)"
    }
}
