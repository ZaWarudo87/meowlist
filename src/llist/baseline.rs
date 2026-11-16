use core::fmt;
use std::collections::LinkedList;
use std::sync::{Arc, Mutex};

use super::ConcurrentLL;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Error(ErrorKind);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    Duplicate(u64),
    Delete(u64),
    Update(u64),
    NotFound(u64),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            ErrorKind::Duplicate(key) => write!(f, "duplicate key at {key}"),
            ErrorKind::Delete(key) => write!(f, "delete error at {key}"),
            ErrorKind::Update(key) => write!(f, "write error at {key}"),
            ErrorKind::NotFound(key) => write!(f, "{key} not found"),
        }
    }
}

impl std::error::Error for Error {}

#[derive(Clone)]
pub struct StdLL {
    ll: Arc<Mutex<LinkedList<(u64, u64)>>>,
}

impl StdLL {
    pub fn new() -> Self {
        Self {
            ll: Arc::new(Mutex::new(LinkedList::new())),
        }
    }
}

impl ConcurrentLL<u64, Error> for StdLL {
    fn insert(&self, k: u64, v: u64) -> Result<(), Error> {
        let mut ll = self.ll.lock().unwrap();
        if ll.iter().any(|(key, _)| *key == k) {
            return Err(Error(ErrorKind::Duplicate(k)));
        }
        ll.push_back((k, v));
        Ok(())
    }

    fn update(&self, k: u64, v: u64) -> Result<(), Error> {
        let mut ll = self.ll.lock().unwrap();
        if let Some((_, val)) = ll.iter_mut().find(|(i, _)| *i == k) {
            *val = v;
            Ok(())
        } else {
            Err(Error(ErrorKind::Update(k)))
        }
    }

    fn search(&self, k: u64) -> Result<u64, Error> {
        let ll = self.ll.lock().unwrap();
        ll.iter()
            .find(|(key, _)| *key == k)
            .ok_or(Error(ErrorKind::NotFound(k)))
            .map(|(_, v)| *v)
    }

    fn delete(&self, k: u64) -> Result<(), Error> {
        let mut ll = self.ll.lock().unwrap();
        if let Some(pos) = ll.iter().position(|(i, _)| *i == k) {
            let mut idx = ll.split_off(pos);
            idx.pop_front();
            ll.append(&mut idx);
            Ok(())
        } else {
            Err(Error(ErrorKind::Delete(k)))
        }
    }

    fn name(&self) -> &'static str {
        "Std-LinkedList-Mutex (baseline)"
    }
}
