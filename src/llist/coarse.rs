use std::ptr;
use std::sync::RwLock;

use super::{ConcurrentLL, ErrorKind, LLError};

struct Node<T> {
    key: u64,
    val: Option<T>,
    next: *mut Node<T>,
}

struct CoarseInner<T> {
    head: *mut Node<T>,
    tail: *mut Node<T>,
}

unsafe impl<T: Send> Send for CoarseInner<T> {}
unsafe impl<T: Sync> Sync for CoarseInner<T> {}

impl<T> Drop for CoarseInner<T> {
    fn drop(&mut self) {
        let mut curr = self.head;
        while !curr.is_null() {
            unsafe {
                let next = (*curr).next;
                drop(Box::from_raw(curr));
                curr = next;
            }
        }
    }
}

pub struct CoarseGrainedLL<T> {
    inner: RwLock<CoarseInner<T>>,
}

impl<T> CoarseGrainedLL<T> {
    pub fn new() -> Self {
        let tail = Box::into_raw(Box::new(Node {
            key: 0,
            val: None,
            next: ptr::null_mut(),
        }));
        let head = Box::into_raw(Box::new(Node {
            key: 0,
            val: None,
            next: tail,
        }));

        Self {
            inner: RwLock::new(CoarseInner { head, tail }),
        }
    }
}

impl<T> Default for CoarseGrainedLL<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Clone + Send + Sync> ConcurrentLL<T, LLError> for CoarseGrainedLL<T> {
    fn search(&self, k: u64) -> Result<T, LLError> {
        let guard = self.inner.read().unwrap();
        unsafe {
            let mut c = (*guard.head).next;
            while c != guard.tail && (*c).key < k {
                c = (*c).next;
            }
            if c != guard.tail && (*c).key == k {
                Ok((*c).val.as_ref().expect("Data node must have value").clone())
            } else {
                Err(LLError::new(ErrorKind::NotFound(k)))
            }
        }
    }

    fn insert(&self, k: u64, v: T) -> Result<(), LLError> {
        #[allow(clippy::readonly_write_lock)]
        let guard = self.inner.write().unwrap();
        unsafe {
            let mut p = guard.head;
            let mut c = (*p).next;
            while c != guard.tail && (*c).key < k {
                p = c;
                c = (*c).next;
            }
            if c != guard.tail && (*c).key == k {
                return Err(LLError::new(ErrorKind::Duplicate(k)));
            }
            let new_node = Box::into_raw(Box::new(Node {
                key: k,
                val: Some(v),
                next: c,
            }));
            (*p).next = new_node;
            Ok(())
        }
    }

    fn update(&self, k: u64, v: T) -> Result<(), LLError> {
        #[allow(clippy::readonly_write_lock)]
        let guard = self.inner.write().unwrap();
        unsafe {
            let mut c = (*guard.head).next;
            while c != guard.tail && (*c).key < k {
                c = (*c).next;
            }
            if c == guard.tail || (*c).key != k {
                return Err(LLError::new(ErrorKind::Update(k)));
            }
            (*c).val = Some(v);
            Ok(())
        }
    }

    fn delete(&self, k: u64) -> Result<(), LLError> {
        #[allow(clippy::readonly_write_lock)]
        let guard = self.inner.write().unwrap();
        unsafe {
            let mut p = guard.head;
            let mut c = (*p).next;
            while c != guard.tail && (*c).key < k {
                p = c;
                c = (*c).next;
            }
            if c == guard.tail || (*c).key != k {
                return Err(LLError::new(ErrorKind::Delete(k)));
            }
            (*p).next = (*c).next;
            drop(Box::from_raw(c));
            Ok(())
        }
    }

    fn name(&self) -> &'static str {
        "Coarse-Grained-RWLock"
    }
}
