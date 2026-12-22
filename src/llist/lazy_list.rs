use std::{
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
        loop {
            let curr_node = unsafe { self.curr.as_ref() }.unwrap();
            match &curr_node.elem {
                NodeKind::Elem { key, value } => {
                    self.curr = curr_node.next.load(Ordering::Acquire, self.guard);
                    if curr_node.mark.load(Ordering::Acquire) {
                        continue;
                    }
                    let val_ptr = value.load(Ordering::Acquire, self.guard);
                    return Some((key, unsafe { val_ptr.as_ref() }.unwrap()));
                }
                NodeKind::Head => panic!("This should not happened"),
                NodeKind::Tail => return None,
            }
        }
    }
}

enum NodeKind<T: Sized> {
    Elem { key: u64, value: Atomic<T> },
    Head,
    Tail,
}

struct Node<T: Sized> {
    elem: NodeKind<T>,
    next: NodePtr<T>,
    mark: AtomicBool,
    lock: AtomicBool,
}

impl<T: Sized> Drop for Node<T> {
    fn drop(&mut self) {
        if let NodeKind::Elem { value, .. } = &mut self.elem {
            let old = std::mem::replace(value, Atomic::null());
            unsafe {
                if let Some(owned) = old.try_into_owned() {
                    drop(owned);
                }
            }
        }
    }
}

struct LockGuard<'a> {
    lock: &'a AtomicBool,
}

impl Drop for LockGuard<'_> {
    fn drop(&mut self) {
        self.lock.store(false, Ordering::Release);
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

    fn scan<'a>(
        &self,
        target_key: u64,
        guard: &'a Guard,
    ) -> (Shared<'a, Node<T>>, Shared<'a, Node<T>>) {
        let mut prev = self.head.load(Ordering::Acquire, guard);
        let prev_node = unsafe { prev.as_ref() }.unwrap();
        let mut curr = prev_node.next.load(Ordering::Acquire, guard);

        loop {
            let curr_node = unsafe { curr.as_ref() }.unwrap();
            match &curr_node.elem {
                NodeKind::Elem { key, .. } if *key < target_key => {
                    prev = curr;
                    curr = curr_node.next.load(Ordering::Acquire, guard);
                }
                NodeKind::Elem { .. } | NodeKind::Tail => {
                    return (prev, curr);
                }
                NodeKind::Head => {
                    panic!("Get 'Head' node at place other than 1st! This should not happened")
                }
            }
        }
    }

    fn validate<'a>(
        prev: Shared<'a, Node<T>>,
        curr: Shared<'a, Node<T>>,
        guard: &'a Guard,
    ) -> bool {
        let prev_node = unsafe { prev.as_ref() }.unwrap();
        let curr_node = unsafe { curr.as_ref() }.unwrap();
        !prev_node.mark.load(Ordering::Acquire)
            && !curr_node.mark.load(Ordering::Acquire)
            && prev_node.next.load(Ordering::Acquire, guard) == curr
    }

    fn iter<'a>(&self, guard: &'a Guard) -> Iter<'a, T> {
        let head = self.head.load(Ordering::Acquire, guard);
        let curr = unsafe { head.as_ref() }
            .unwrap()
            .next
            .load(Ordering::Acquire, guard);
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
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            std::hint::spin_loop();
        }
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
        loop {
            let (prev, curr) = self.scan(k, guard);
            let prev_node = unsafe { prev.as_ref() }.unwrap();
            let curr_node = unsafe { curr.as_ref() }.unwrap();
            let _prev_lock = prev_node.lock();
            let _curr_lock = curr_node.lock();

            if !Self::validate(prev, curr, guard) {
                continue;
            }

            if let NodeKind::Elem { key, .. } = &curr_node.elem
                && *key == k
            {
                return Err(Error::from(super::ErrorKind::Duplicate(k)));
            }

            let new_node = Owned::new(Node {
                elem: NodeKind::Elem {
                    key: k,
                    value: Atomic::new(v),
                },
                next: Atomic::from(curr),
                mark: AtomicBool::new(false),
                lock: AtomicBool::new(false),
            });
            prev_node.next.store(new_node, Ordering::Release);
            return Ok(());
        }
    }

    fn update(&self, k: u64, v: T) -> Result<(), Error> {
        let guard = &epoch::pin();
        let (_, curr) = self.scan(k, guard);
        let curr_node = unsafe { curr.as_ref() }.unwrap();

        match &curr_node.elem {
            NodeKind::Elem { key, value } if *key == k => {
                let _curr_lock = curr_node.lock();
                if curr_node.mark.load(Ordering::Acquire) {
                    return Err(Error::from(super::ErrorKind::Update(k)));
                }
                let old = value.swap(Owned::new(v), Ordering::AcqRel, guard);
                unsafe { guard.defer_destroy(old) };
                Ok(())
            }
            _ => Err(Error::from(super::ErrorKind::Update(k))),
        }
    }

    fn search(&self, k: u64) -> Result<T, Error> {
        let guard = &epoch::pin();
        let (_, curr) = self.scan(k, guard);
        let curr_node = unsafe { curr.as_ref() }.unwrap();

        match &curr_node.elem {
            NodeKind::Elem { key, value }
                if *key == k && !curr_node.mark.load(Ordering::Acquire) =>
            {
                let val_ptr = value.load(Ordering::Acquire, guard);
                Ok(unsafe { val_ptr.as_ref() }.unwrap().clone())
            }
            _ => Err(Error::not_found(k)),
        }
    }

    fn delete(&self, k: u64) -> Result<(), Error> {
        let guard = &epoch::pin();
        loop {
            let (prev, curr) = self.scan(k, guard);
            let prev_node = unsafe { prev.as_ref() }.unwrap();
            let curr_node = unsafe { curr.as_ref() }.unwrap();
            let prev_lock = prev_node.lock();
            let curr_lock = curr_node.lock();

            if !Self::validate(prev, curr, guard) {
                continue;
            }

            match &curr_node.elem {
                NodeKind::Elem { key, .. } if *key == k => {
                    curr_node.mark.store(true, Ordering::Release);
                    let next = curr_node.next.load(Ordering::Acquire, guard);
                    prev_node.next.store(next, Ordering::Release);
                    drop(curr_lock);
                    drop(prev_lock);
                    unsafe { guard.defer_destroy(curr) };
                    return Ok(());
                }
                _ => {
                    return Err(Error::from(super::ErrorKind::Delete(k)));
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
        unsafe {
            let guard = epoch::unprotected();
            let mut curr = self.head.load(Ordering::Relaxed, guard);
            while !curr.is_null() {
                let owned = curr.into_owned();
                curr = owned.next.load(Ordering::Relaxed, guard);
                drop(owned);
            }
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
