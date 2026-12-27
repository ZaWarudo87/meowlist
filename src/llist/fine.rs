use std::ptr;
use std::sync::{Mutex, MutexGuard};

use super::{ConcurrentLL, ErrorKind, LLError};
// use spin::{Mutex, MutexGuard};

struct NodeInner<T> {
    val: Option<T>,
    next: *mut Node<T>,
}

#[repr(align(64))]
struct Node<T> {
    key: u64,
    inner: Mutex<NodeInner<T>>,
}

pub struct FineGrainedLL<T> {
    head: *mut Node<T>,
    tail: *mut Node<T>,
}

unsafe impl<T: Send> Send for FineGrainedLL<T> {}
unsafe impl<T: Send + Sync> Sync for FineGrainedLL<T> {}

impl<T> FineGrainedLL<T> {
    pub fn new() -> Self {
        let tail = Box::into_raw(Box::new(Node {
            key: 0,
            inner: Mutex::new(NodeInner {
                val: None,
                next: ptr::null_mut(),
            }),
        }));
        let head = Box::into_raw(Box::new(Node {
            key: 0,
            inner: Mutex::new(NodeInner {
                val: None,
                next: tail,
            }),
        }));

        Self { head, tail }
    }

    fn with_locked<F, R>(&self, k: u64, f: F) -> R
    where
        F: FnOnce(&mut NodeInner<T>, *mut Node<T>, &mut NodeInner<T>) -> (R, Option<*mut Node<T>>),
    {
        unsafe {
            let mut p_guard: MutexGuard<'_, NodeInner<T>> = (*self.head).inner.lock().unwrap();
            let mut c = p_guard.next;
            let mut c_guard: MutexGuard<'_, NodeInner<T>> = (*c).inner.lock().unwrap();

            while c != self.tail && (*c).key < k {
                drop(p_guard);
                p_guard = c_guard;
                c = p_guard.next;
                c_guard = (*c).inner.lock().unwrap();
            }

            let (result, retired) = f(&mut p_guard, c, &mut c_guard);

            drop(c_guard);
            drop(p_guard);

            if let Some(node_ptr) = retired {
                drop(Box::from_raw(node_ptr));
            }

            result
        }
    }
}

impl<T> Default for FineGrainedLL<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Drop for FineGrainedLL<T> {
    fn drop(&mut self) {
        let mut curr = self.head;
        while !curr.is_null() {
            unsafe {
                let next = (*curr).inner.get_mut().unwrap().next;
                drop(Box::from_raw(curr));
                curr = next;
            }
        }
    }
}

impl<T: Clone + Send + Sync> ConcurrentLL<T, LLError> for FineGrainedLL<T> {
    fn search(&self, k: u64) -> Result<T, LLError> {
        self.with_locked(k, |_p_guard, c, c_guard| {
            let res = if c == self.tail || unsafe { (*c).key } != k {
                Err(LLError::new(ErrorKind::NotFound(k)))
            } else {
                Ok(c_guard.val.as_ref().expect("Data node must have value").clone())
            };
            (res, None)
        })
    }

    fn insert(&self, k: u64, v: T) -> Result<(), LLError> {
        self.with_locked(k, |p_guard, c, _c_guard| {
            if c != self.tail && unsafe { (*c).key } == k {
                return (Err(LLError::new(ErrorKind::Duplicate(k))), None);
            }
            let new_node = Box::into_raw(Box::new(Node {
                key: k,
                inner: Mutex::new(NodeInner {
                    val: Some(v),
                    next: c,
                }),
            }));
            p_guard.next = new_node;
            (Ok(()), None)
        })
    }

    fn update(&self, k: u64, v: T) -> Result<(), LLError> {
        self.with_locked(k, |_p_guard, c, c_guard| {
            if c == self.tail || unsafe { (*c).key } != k {
                (Err(LLError::new(ErrorKind::Update(k))), None)
            } else {
                c_guard.val = Some(v);
                (Ok(()), None)
            }
        })
    }

    fn delete(&self, k: u64) -> Result<(), LLError> {
        self.with_locked(k, |p_guard, c, c_guard| {
            if c == self.tail || unsafe { (*c).key } != k {
                return (Err(LLError::new(ErrorKind::Delete(k))), None);
            }
            p_guard.next = c_guard.next;
            (Ok(()), Some(c))
        })
    }

    fn name(&self) -> &'static str {
        "Fine-Grained-HandOverHand"
    }
}
