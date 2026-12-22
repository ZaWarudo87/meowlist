use std::fmt::{self, Display};
use std::sync::atomic::Ordering;

use super::{ConcurrentLL, ErrorKind, LLError};
use crate::workload::Elem;
use crossbeam_epoch::{self as epoch, Atomic, Guard, Owned, Shared};

type AtomicNodePtr<T> = Atomic<Node<T>>;
struct Node<T: Sized + Eq + PartialEq> {
    val: NodeType<T>,
    next: AtomicNodePtr<T>,
}

enum NodeType<T: Sized + Eq + PartialEq> {
    Head,
    Tail,
    Elem { key: u64, value: Atomic<T> },
}

impl<T: Sized + Eq + PartialEq> Drop for Node<T> {
    fn drop(&mut self) {
        if let NodeType::Elem { value, .. } = &mut self.val {
            let old = std::mem::replace(value, Atomic::null());
            unsafe {
                if let Some(owned) = old.try_into_owned() {
                    drop(owned);
                }
            }
        }
    }
}

pub struct Iter<'a, T: Eq + PartialEq> {
    guard: &'a epoch::Guard,
    curr: Shared<'a, Node<T>>,
}

pub struct HarrisLinkedList<T: Sized + Eq + PartialEq> {
    head: AtomicNodePtr<T>,
}

impl<'a, T: Eq + PartialEq> Iterator for Iter<'a, T> {
    type Item = (&'a u64, &'a T);
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let curr_ptr = self.curr.with_tag(0);
            let curr_node = unsafe { curr_ptr.as_ref() }.unwrap();
            let next_ptr = curr_node.next.load(Ordering::Acquire, self.guard);
            match &curr_node.val {
                NodeType::Elem { key, value } => {
                    self.curr = next_ptr.with_tag(0);
                    if next_ptr.tag() == 1 {
                        continue;
                    }
                    let val_ptr = value.load(Ordering::Acquire, self.guard);
                    return Some((key, unsafe { val_ptr.as_ref() }.unwrap()));
                }
                NodeType::Head => panic!("This should not happened"),
                NodeType::Tail => return None,
            }
        }
    }
}

impl<T: Sized + Eq + PartialEq> HarrisLinkedList<T> {
    pub fn new() -> Self {
        let tail = Atomic::new(Node {
            val: NodeType::Tail,
            next: Atomic::null(),
        });
        let head = Atomic::new(Node {
            val: NodeType::Head,
            next: tail,
        });
        Self { head }
    }

    fn find<'a>(&self, key: u64, guard: &'a Guard) -> (Shared<'a, Node<T>>, Shared<'a, Node<T>>) {
        'retry: loop {
            let mut prev = self.head.load(Ordering::Acquire, guard).with_tag(0);
            let mut prev_node = unsafe { prev.as_ref() }.unwrap();
            let mut curr = prev_node.next.load(Ordering::Acquire, guard);
            if curr.tag() == 1 {
                continue 'retry;
            }

            loop {
                let curr_clean = curr.with_tag(0);
                let curr_node = unsafe { curr_clean.as_ref() }.unwrap();
                let curr_next = curr_node.next.load(Ordering::Acquire, guard);

                if curr_next.tag() == 1 {
                    if prev_node
                        .next
                        .compare_exchange(
                            curr_clean,
                            curr_next.with_tag(0),
                            Ordering::AcqRel,
                            Ordering::Acquire,
                            guard,
                        )
                        .is_ok()
                    {
                        unsafe { guard.defer_destroy(curr_clean) };
                        curr = curr_next.with_tag(0);
                        continue;
                    } else {
                        continue 'retry;
                    }
                }

                match &curr_node.val {
                    NodeType::Tail => return (prev, curr_clean),
                    NodeType::Elem { key: node_key, .. } if *node_key >= key => {
                        return (prev, curr_clean);
                    }
                    NodeType::Elem { .. } => {
                        prev = curr_clean;
                        prev_node = curr_node;
                        curr = curr_next;
                    }
                    NodeType::Head => panic!("This shouldn't happened"),
                }
            }
        }
    }

    pub fn iter<'a>(&self, guard: &'a Guard) -> Iter<'a, T> {
        let head_node = unsafe {
            self.head
                .load(Ordering::Acquire, guard)
                .with_tag(0)
                .as_ref()
        }
        .unwrap();
        Iter {
            guard,
            curr: head_node.next.load(Ordering::Acquire, guard).with_tag(0),
        }
    }
}

impl<T: Sized + Eq + PartialEq> Default for HarrisLinkedList<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T, E> From<E> for HarrisLinkedList<T>
where
    T: Clone + Send + Sync + Sized + Eq + PartialEq,
    E: AsRef<[T]>,
{
    fn from(value: E) -> Self {
        value.as_ref().iter().rev().cloned().collect()
    }
}

impl<E> FromIterator<E> for HarrisLinkedList<E>
where
    E: Clone + Eq + PartialEq + Send + Sync,
{
    fn from_iter<T: IntoIterator<Item = E>>(iter: T) -> Self {
        let list = Self::new();
        for (idx, elem) in iter.into_iter().enumerate() {
            list.insert(idx as _, elem.clone()).unwrap();
        }
        list
    }
}

impl<E> FromIterator<(u64, E)> for HarrisLinkedList<E>
where
    E: Clone + Eq + PartialEq + Send + Sync,
{
    fn from_iter<T: IntoIterator<Item = (u64, E)>>(iter: T) -> Self {
        let list = Self::new();
        for (idx, elem) in iter.into_iter() {
            list.insert(idx as _, elem.clone()).unwrap();
        }
        list
    }
}

impl<E> FromIterator<(usize, E)> for HarrisLinkedList<E>
where
    E: Clone + Eq + PartialEq + Send + Sync,
{
    fn from_iter<T: IntoIterator<Item = (usize, E)>>(iter: T) -> Self {
        let list = Self::new();
        for (idx, elem) in iter.into_iter() {
            list.insert(idx as _, elem.clone()).unwrap();
        }
        list
    }
}

impl<'a> FromIterator<&'a Elem> for HarrisLinkedList<u64> {
    fn from_iter<I: IntoIterator<Item = &'a Elem>>(iter: I) -> Self {
        let list = Self::new();

        for e in iter {
            list.insert(e.get_id(), e.get_value()).unwrap();
        }
        list
    }
}

impl<T: Eq + PartialEq> Drop for HarrisLinkedList<T> {
    fn drop(&mut self) {
        unsafe {
            let guard = epoch::unprotected();
            let mut curr = self.head.load(Ordering::Relaxed, guard).with_tag(0);

            while !curr.is_null() {
                let owned = curr.into_owned();
                curr = owned.next.load(Ordering::Relaxed, guard).with_tag(0);
                drop(owned);
            }
        }
    }
}

impl<T: Sized + Clone + Send + Sync + fmt::Debug + Eq + PartialEq> Display for HarrisLinkedList<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let guard = &epoch::pin();
        let l = self.iter(guard);
        for (k, v) in l {
            write!(f, "({}, {:?}) ", k, v)?;
        }
        Ok(())
    }
}

impl<T: Clone + Send + Sync + Sized + Eq + PartialEq> ConcurrentLL<T, LLError>
    for HarrisLinkedList<T>
{
    fn insert(&self, k: u64, v: T) -> Result<(), LLError> {
        let guard = &epoch::pin();
        let mut new_node = Owned::new(Node {
            val: NodeType::Elem {
                key: k,
                value: Atomic::new(v),
            },
            next: Atomic::null(),
        });

        loop {
            let (prev, curr) = self.find(k, guard);
            let curr_node = unsafe { curr.as_ref() }.unwrap();

            if let NodeType::Elem { key, .. } = &curr_node.val
                && *key == k
            {
                return Err(LLError(ErrorKind::Duplicate(k)));
            }

            let prev_node = unsafe { prev.as_ref() }.unwrap();
            new_node.next.store(curr, Ordering::Relaxed);

            match prev_node.next.compare_exchange(
                curr,
                new_node,
                Ordering::AcqRel,
                Ordering::Acquire,
                guard,
            ) {
                Ok(_) => return Ok(()),
                Err(e) => new_node = e.new,
            }
        }
    }

    fn update(&self, k: u64, v: T) -> Result<(), LLError> {
        let guard = &epoch::pin();
        let (_, curr) = self.find(k, guard);
        let curr_node = unsafe { curr.as_ref() }.unwrap();

        match &curr_node.val {
            NodeType::Elem { key, value } if *key == k => {
                if curr_node.next.load(Ordering::Acquire, guard).tag() != 0 {
                    return Err(LLError::new(ErrorKind::Update(k)));
                }
                let old = value.swap(Owned::new(v), Ordering::AcqRel, guard);
                unsafe { guard.defer_destroy(old) };
                Ok(())
            }
            _ => Err(LLError::new(ErrorKind::Update(k))),
        }
    }

    fn search(&self, k: u64) -> Result<T, LLError> {
        let guard = &epoch::pin();
        let (_, curr) = self.find(k, guard);
        let curr_node = unsafe { curr.as_ref() }.unwrap();

        match &curr_node.val {
            NodeType::Elem { key, value }
                if *key == k && curr_node.next.load(Ordering::Acquire, guard).tag() == 0 =>
            {
                let val_ptr = value.load(Ordering::Acquire, guard);
                Ok(unsafe { val_ptr.as_ref() }.unwrap().clone())
            }
            _ => Err(LLError::new(ErrorKind::NotFound(k))),
        }
    }

    fn delete(&self, k: u64) -> Result<(), LLError> {
        let guard = &epoch::pin();
        loop {
            let (prev, curr) = self.find(k, guard);
            let curr_node = unsafe { curr.as_ref() }.unwrap();

            match &curr_node.val {
                NodeType::Elem { key, .. } if *key == k => {}
                _ => return Err(LLError::new(ErrorKind::Delete(k))),
            }

            let succ = curr_node.next.load(Ordering::Acquire, guard);
            if succ.tag() == 1 {
                continue;
            }

            if curr_node
                .next
                .compare_exchange(
                    succ.with_tag(0),
                    succ.with_tag(1),
                    Ordering::AcqRel,
                    Ordering::Acquire,
                    guard,
                )
                .is_err()
            {
                continue;
            }

            let prev_node = unsafe { prev.as_ref() }.unwrap();
            if prev_node
                .next
                .compare_exchange(
                    curr.with_tag(0),
                    succ.with_tag(0),
                    Ordering::AcqRel,
                    Ordering::Acquire,
                    guard,
                )
                .is_ok()
            {
                unsafe { guard.defer_destroy(curr.with_tag(0)) };
            }

            return Ok(());
        }
    }

    fn name(&self) -> &'static str {
        "Harris-Linked-List"
    }
}

/*
 * // next 是原子 (pointer, mark)；以下操作都在 MEMORY_GUARD 內執行
FIND_CLEAN(k):
  retry:
    p = HEAD; c = PTR(LOAD(p.next))
    while c != TAIL:
        succ, marked = LOAD(c.next)
        if marked:
            if !CAS(p.next, (c,false), (succ,false)): goto retry
            RETIRE_ONCE(c)         // 成功斷鏈者安排安全回收
            c = succ
        else:
            if c.key == k: return p, c
            p = c; c = succ
    return p, TAIL

SEARCH(k):
    p, c = FIND_CLEAN(k)
    return c != TAIL and !IS_MARKED(LOAD(c.next))

INSERT(k):
    repeat:
        p, c = FIND_CLEAN(k)
        if c != TAIL: return false
        n = NEW_NODE(k, next=(TAIL,false))
        if CAS(p.next, (TAIL,false), (n,false)): return true
        DISCARD_UNPUBLISHED(n)       // CAS 失敗，重掃並重新檢查重複 Key

DELETE(k):
    repeat:
        p, c = FIND_CLEAN(k)
        if c == TAIL: return false
        succ, marked = LOAD(c.next)
        if marked: continue
        if !CAS(c.next, (succ,false), (succ,true)): continue
        if CAS(p.next, (c,false), (succ,false)):
            RETIRE_ONCE(c)
        return true                 // 即使實體移除失敗，別的執行緒也能協助
*/
