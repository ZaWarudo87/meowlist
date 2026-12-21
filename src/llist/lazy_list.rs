use std::{
    cell::UnsafeCell,
    fmt::{self, Debug, Display},
    sync::atomic::{AtomicBool, Ordering},
};

use crate::workload::Elem;

use super::ConcurrentLL;
use crossbeam_epoch::{self as epoch, Atomic, Guard, Owned, Shared};

type NodePtr<T> = Atomic<Node<T>>;

pub struct LazyList<T: Sized> {
    head: NodePtr<T>,
}

pub struct Iter<'a, T> {
    guard: &'a epoch::Guard,
    curr: Shared<'a, Node<T>>,
}

impl<'a, T> Iterator for Iter<'a, T> {
    type Item = (&'a u64, &'a T);
    fn next(&mut self) -> Option<Self::Item> {
        let curr_node = unsafe { self.curr.as_ref() }.unwrap();
        match &curr_node.elem {
            NodeKind::Elem { key, value } => {
                self.curr = curr_node.next.load(Ordering::Relaxed, self.guard);
                Some((key, unsafe { &*value.get() }))
            }
            NodeKind::Head => panic!("This should not happened"),
            NodeKind::Tail => None,
        }
    }
}

enum NodeKind<T: Sized> {
    Elem { key: u64, value: UnsafeCell<T> },
    Head,
    Tail,
}

struct Node<T: Sized> {
    elem: NodeKind<T>,
    next: NodePtr<T>,
    mark: AtomicBool,
    lock: AtomicBool,
}

unsafe impl<T> Sync for Node<T> {}
unsafe impl<T> Send for Node<T> {}

struct LockGuard<'a> {
    lock: &'a AtomicBool,
}

impl Drop for LockGuard<'_> {
    fn drop(&mut self) {
        while self
            .lock
            .compare_exchange(true, false, Ordering::Release, Ordering::Relaxed)
            .is_err()
        {}
    }
}

#[derive(Debug)]
pub struct Error(ErrorKind);

#[derive(Debug)]
pub enum ErrorKind {
    Concurrent(super::LLError),
}

impl Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            ErrorKind::Concurrent(e) => write!(f, "{e}"),
        }
    }
}

impl Error {
    pub fn kind(self) -> ErrorKind {
        self.0
    }

    fn not_found(k: u64) -> Self {
        Error::from(super::ErrorKind::NotFound(k))
    }
}

impl From<super::LLError> for Error {
    fn from(value: super::LLError) -> Self {
        Self(ErrorKind::Concurrent(value))
    }
}

impl From<super::ErrorKind> for Error {
    fn from(value: super::ErrorKind) -> Self {
        Self(ErrorKind::Concurrent(super::LLError::new(value)))
    }
}

impl std::error::Error for Error {}

impl<L, E> From<L> for LazyList<E>
where
    E: Clone + Send + Sync,
    L: AsRef<[E]>,
{
    fn from(value: L) -> Self {
        value.as_ref().iter().rev().cloned().collect()
    }
}

impl<E> FromIterator<E> for LazyList<E>
where
    E: Clone + Send + Sync,
{
    fn from_iter<I: IntoIterator<Item = E>>(iter: I) -> Self {
        let list = Self::new();
        for (idx, elem) in iter.into_iter().enumerate() {
            list.insert(idx as _, elem.clone()).unwrap();
        }
        list
    }
}

impl<E> FromIterator<(usize, E)> for LazyList<E>
where
    E: Clone + Send + Sync,
{
    fn from_iter<I: IntoIterator<Item = (usize, E)>>(iter: I) -> Self {
        let list = Self::new();
        for (idx, elem) in iter {
            list.insert(idx as _, elem.clone()).unwrap();
        }
        list
    }
}

impl<'a> FromIterator<&'a Elem> for LazyList<u64> {
    fn from_iter<I>(iter: I) -> Self
    where
        I: IntoIterator<Item = &'a Elem>,
    {
        let list = Self::new();

        for e in iter {
            list.insert(e.get_id(), e.get_value()).unwrap();
        }
        list
    }
}

impl<E> FromIterator<(u64, E)> for LazyList<E>
where
    E: Clone + Send + Sync,
{
    fn from_iter<I: IntoIterator<Item = (u64, E)>>(iter: I) -> Self {
        let list = Self::new();
        for (idx, elem) in iter {
            list.insert(idx, elem.clone()).unwrap();
        }
        list
    }
}

enum ScanResult<'a, T> {
    Ok {
        prev: Shared<'a, Node<T>>,
        curr: Shared<'a, Node<T>>,
    },
    Tail {
        curr: Shared<'a, Node<T>>,
    },
}

impl<T: Clone> LazyList<T> {
    pub fn new() -> Self {
        let tail = NodePtr::new(Node {
            elem: NodeKind::Tail,
            next: Atomic::null(),
            mark: AtomicBool::default(),
            lock: AtomicBool::default(),
        });
        let head = NodePtr::new(Node {
            elem: NodeKind::Head,
            next: tail,
            mark: AtomicBool::default(),
            lock: AtomicBool::default(),
        });
        Self { head }
    }

    fn scan<'a>(&self, target_key: u64, guard: &'a Guard) -> ScanResult<'a, T> {
        let local_guard = &epoch::pin();

        let mut prev = &self.head;
        let mut curr = {
            let prev_node = prev.load(Ordering::SeqCst, local_guard);
            &unsafe { prev_node.as_ref() }.unwrap().next
        };

        loop {
            let curr_ptr = curr.load(Ordering::SeqCst, local_guard);

            if curr_ptr.is_null() {
                break ScanResult::Tail {
                    curr: prev.load(Ordering::SeqCst, guard),
                };
            }

            let curr_node = unsafe { curr_ptr.as_ref() }.unwrap();

            match &curr_node.elem {
                NodeKind::Elem { key, value: _ } if target_key <= *key => {
                    break ScanResult::Ok {
                        prev: prev.load(Ordering::SeqCst, guard),
                        curr: curr.load(Ordering::SeqCst, guard),
                    };
                }
                NodeKind::Elem { key: _, value: _ } => {
                    prev = curr;
                    curr = &curr_node.next;
                }
                NodeKind::Tail => {
                    break ScanResult::Tail {
                        curr: prev.load(Ordering::SeqCst, guard),
                    };
                }
                NodeKind::Head => {
                    panic!("Get 'Head' node at place other than 1st! This should not happened")
                }
            }
        }
    }

    fn iter<'a>(&self, guard: &'a Guard) -> Iter<'a, T> {
        let head = self.head.load(Ordering::Relaxed, guard);
        let curr = unsafe { head.as_ref() }
            .unwrap()
            .next
            .load(Ordering::Relaxed, guard);
        Iter { curr, guard }
    }
}

impl<T: Clone> Default for LazyList<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Sized> Node<T> {
    fn lock(&self) -> LockGuard<'_> {
        while self
            .lock
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {}
        LockGuard { lock: &self.lock }
    }
}

impl<T: Sized + Clone + Send + Sync + fmt::Debug> Display for LazyList<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let guard = &epoch::pin();
        let l = self.iter(guard);
        for (k, v) in l {
            write!(f, "({}, {:?}) ", k, v)?;
        }
        Ok(())
    }
}

impl<T: Sized + Clone + Send + Sync> ConcurrentLL<T, Error> for LazyList<T> {
    fn insert(&self, k: u64, v: T) -> Result<(), Error> {
        let guard = &epoch::pin();
        let (curr_node, _) = match self.scan(k, guard) {
            ScanResult::Ok { prev, curr } => {
                let curr_node = unsafe { curr.as_ref() }.unwrap();
                let prev_node = unsafe { prev.as_ref() }.unwrap();
                let curr_lock = curr_node.lock();
                let prev_lock = prev_node.lock();

                if let NodeKind::Elem { key, value: _ } = &unsafe { curr.as_ref() }.unwrap().elem {
                    match k.cmp(key) {
                        std::cmp::Ordering::Less => (curr_node, curr_lock),
                        std::cmp::Ordering::Equal => {
                            return Err(Error::from(super::ErrorKind::Duplicate(k)));
                        }
                        std::cmp::Ordering::Greater => (prev_node, prev_lock),
                    }
                } else {
                    panic!("Current node must be 'Elem'! This should not happened");
                }
            }
            ScanResult::Tail { curr } => {
                let node = unsafe { curr.as_ref() }.unwrap();
                (node, node.lock())
            }
        };

        if curr_node.mark.load(Ordering::SeqCst) {
            return Err(Error::from(super::ErrorKind::Delete(k)));
        }

        let mut new_node = Owned::new(Node {
            elem: NodeKind::Elem {
                key: k,
                value: UnsafeCell::new(v),
            },
            next: Atomic::null(),
            mark: AtomicBool::default(),
            lock: AtomicBool::default(),
        });

        loop {
            let current_node_next = curr_node.next.load(Ordering::Acquire, guard);
            new_node.next.store(current_node_next, Ordering::Relaxed);

            match curr_node.next.compare_exchange(
                current_node_next,
                new_node,
                Ordering::SeqCst,
                Ordering::SeqCst,
                guard,
            ) {
                Ok(_) => break Ok(()),
                Err(e) => new_node = e.new,
            }
        }
    }

    fn update(&self, k: u64, v: T) -> Result<(), Error> {
        let guard = &epoch::pin();
        let ScanResult::Ok { prev: _, curr } = self.scan(k, guard) else {
            return Err(Error::not_found(k));
        };
        let node = unsafe { curr.as_ref() }.unwrap();

        let _ = node.lock();
        match &node.elem {
            NodeKind::Elem { key, value } if *key == k => {
                *unsafe { &mut *value.get() } = v;
                Ok(())
            }
            _ => Err(Error::not_found(k)),
        }
    }

    fn search(&self, k: u64) -> Result<T, Error> {
        let guard = &epoch::pin();
        let ScanResult::Ok { prev: _, curr } = self.scan(k, guard) else {
            return Err(Error::not_found(k));
        };
        let curr_node = unsafe { curr.as_ref() }.unwrap();

        match &curr_node.elem {
            NodeKind::Elem { key, value }
                if !curr_node.mark.load(Ordering::Acquire) && *key == k =>
            {
                Ok(unsafe { &*value.get() }.clone())
            }
            _ => Err(Error::from(super::LLError::new(
                super::ErrorKind::NotFound(k),
            ))),
        }
    }

    fn delete(&self, k: u64) -> Result<(), Error> {
        let guard = &epoch::pin();
        loop {
            let ScanResult::Ok { prev, curr } = self.scan(k, guard) else {
                break Err(Error::not_found(k));
            };

            let curr_node = unsafe { curr.as_ref() }.unwrap();
            let prev_node = unsafe { prev.as_ref() }.unwrap();

            if let NodeKind::Elem { key, value: _ } = &curr_node.elem
                && *key != k
            {
                break Err(Error::not_found(k));
            }

            curr_node
                .mark
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .map_err(|_| Error::from(super::ErrorKind::Delete(k)))?;

            let (curr_lock, _) = (curr_node.lock(), prev_node.lock());

            let current_node_next = curr_node.next.load(Ordering::SeqCst, guard);
            match prev_node.next.compare_exchange(
                curr,
                current_node_next,
                Ordering::SeqCst,
                Ordering::SeqCst,
                guard,
            ) {
                Ok(_) => {
                    drop(curr_lock);
                    let _ = curr_node;

                    unsafe { guard.defer_destroy(curr) };
                    break Ok(());
                }
                Err(_) =>
                /* panic!(
                    "Next pointer of 'Prev' node isn't 'Curr' node! This should not happened"
                ) */
                {
                    continue;
                }
            }
        }
    }

    fn name(&self) -> &'static str {
        "Atomic Read Lazy List"
    }
}

impl<T> Drop for LazyList<T> {
    fn drop(&mut self) {
        let mut curr = &self.head;
        let guard = &epoch::pin();
        loop {
            let curr_node = curr.load(Ordering::Relaxed, guard);
            if curr_node.is_null() {
                break;
            }
            curr = &unsafe { curr_node.as_ref() }.unwrap().next;
            unsafe { guard.defer_destroy(curr_node) };
        }
    }
}

#[cfg(test)]
mod test {
    use crate::llist::lazy_list::LazyList;
    use crossbeam_epoch::{self as epoch};

    #[test]
    fn create_new_list() {
        let l = LazyList::from([0]);
        for (i, elem) in l.iter(&epoch::pin()).enumerate() {
            assert_eq!(*elem.0, i as u64);
            assert_eq!(*elem.1, i as i32);
        }
    }
}

/*
  SCAN(k):
    p = HEAD; c = LOAD(p.next)
    while c != TAIL and c.key != k:
        p = c; c = LOAD(c.next)
    return p, c

FIND_VALID(k):
    repeat:
        p, c = SCAN(k)
        LOCK(p); LOCK(c)
        if !LOAD(p.marked) and !LOAD(c.marked)
           and LOAD(p.next) == c: return p, c
        UNLOCK(c); UNLOCK(p)        // Retry

SEARCH(k):
    WITH_MEMORY_GUARD:
        c = LOAD(HEAD.next)
        while c != TAIL:
            if c.key == k and !LOAD(c.marked): return true
            c = LOAD(c.next)
        return false

INSERT(k):
    WITH_MEMORY_GUARD:
        p, c = FIND_VALID(k)
        if c != TAIL: UNLOCK(c); UNLOCK(p); return false
        STORE(p.next, NEW_NODE(k, next=TAIL, marked=false))
        UNLOCK(c); UNLOCK(p)
        return true

DELETE(k):
    WITH_MEMORY_GUARD:
        p, c = FIND_VALID(k)
        if c == TAIL: UNLOCK(c); UNLOCK(p); return false
        STORE(c.marked, true)       // 邏輯刪除
        STORE(p.next, LOAD(c.next)) // 實體移除
        UNLOCK(c); UNLOCK(p)
        RETIRE(c)
        return true
*/
