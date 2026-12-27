use std::collections::LinkedList;
use std::sync::{Arc, Mutex};

use super::{ConcurrentLL, ErrorKind, LLError};

#[derive(Clone)]
pub struct StdLL<T = u64> {
    ll: Arc<Mutex<LinkedList<(u64, T)>>>,
}

impl<T> StdLL<T> {
    pub fn new() -> Self {
        Self {
            ll: Arc::new(Mutex::new(LinkedList::new())),
        }
    }
}

impl<T> Default for StdLL<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Clone + Send + Sync> ConcurrentLL<T, LLError> for StdLL<T> {
    fn insert(&self, k: u64, v: T) -> Result<(), LLError> {
        let mut ll = self.ll.lock().unwrap();
        let mut pos = 0;
        for (key, _) in ll.iter() {
            if *key == k {
                return Err(LLError::new(ErrorKind::Duplicate(k)));
            }
            if *key > k {
                break;
            }
            pos += 1;
        }
        if pos == ll.len() {
            ll.push_back((k, v));
        } else {
            let mut tail = ll.split_off(pos);
            ll.push_back((k, v));
            ll.append(&mut tail);
        }
        Ok(())
    }

    fn update(&self, k: u64, v: T) -> Result<(), LLError> {
        let mut ll = self.ll.lock().unwrap();
        for (i, val) in ll.iter_mut() {
            if *i == k {
                *val = v;
                return Ok(());
            }
            if *i > k {
                break;
            }
        }
        Err(LLError::new(ErrorKind::Update(k)))
    }

    fn search(&self, k: u64) -> Result<T, LLError> {
        let ll = self.ll.lock().unwrap();
        for (key, v) in ll.iter() {
            if *key == k {
                return Ok(v.clone());
            }
            if *key > k {
                break;
            }
        }
        Err(LLError::new(ErrorKind::NotFound(k)))
    }

    fn delete(&self, k: u64) -> Result<(), LLError> {
        let mut ll = self.ll.lock().unwrap();
        let mut pos = None;
        for (idx, (i, _)) in ll.iter().enumerate() {
            if *i == k {
                pos = Some(idx);
                break;
            }
            if *i > k {
                break;
            }
        }
        if let Some(pos) = pos {
            let mut idx = ll.split_off(pos);
            idx.pop_front();
            ll.append(&mut idx);
            Ok(())
        } else {
            Err(LLError::new(ErrorKind::Delete(k)))
        }
    }

    fn name(&self) -> &'static str {
        "Std-LinkedList-Mutex (baseline)"
    }
}
