use std::fmt::{self, Display};
use std::sync::atomic::{AtomicBool, Ordering};

use super::{ConcurrentLL, ErrorKind, LLError};
use crate::workload::Elem;
use crossbeam_epoch::{self as epoch, Atomic, Guard, Owned, Shared};

type AtomicNodePtr<T> = Atomic<Node<T>>;
struct Node<T: Sized + Eq + PartialEq> {
    mark: AtomicBool,
    val: NodeType<T>,
    next: AtomicNodePtr<T>,
}

#[derive(PartialEq, Eq)]
enum NodeType<T: Sized + Eq + PartialEq> {
    Head,
    Tail,
    Elem { key: u64, value: T },
}

pub struct Iter<'a, T: Eq + PartialEq> {
    guard: &'a epoch::Guard,
    curr: Shared<'a, Node<T>>,
}
enum FindResult<'a, T: Eq + PartialEq> {
    Tail {
        curr: Shared<'a, Node<T>>,
        tail: Shared<'a, Node<T>>,
    },
    Ok {
        left: Shared<'a, Node<T>>,
        right: Shared<'a, Node<T>>,
    },
}

pub struct HarrisLinkedList<T: Sized + Eq + PartialEq> {
    head: AtomicNodePtr<T>,
}

impl<'a, T: Eq + PartialEq> Iterator for Iter<'a, T> {
    type Item = (&'a u64, &'a T);
    fn next(&mut self) -> Option<Self::Item> {
        let curr_node = unsafe { self.curr.as_ref() }.unwrap();
        match &curr_node.val {
            NodeType::Elem { key, value } => {
                self.curr = curr_node.next.load(Ordering::Relaxed, self.guard);
                Some((key, value))
            }
            NodeType::Head => panic!("This should not happened"),
            NodeType::Tail => None,
        }
    }
}

impl<T: Sized + Eq + PartialEq> Node<T> {
    fn try_mark(&self) -> Result<bool, bool> {
        self.mark
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::Relaxed)
    }

    fn is_marked(&self) -> bool {
        self.mark.load(Ordering::Relaxed)
    }
}

impl<T: Sized + Eq + PartialEq> HarrisLinkedList<T> {
    pub fn new() -> Self {
        let tail = Atomic::new(Node {
            mark: AtomicBool::default(),
            val: NodeType::Tail,
            next: Atomic::null(),
        });
        let head = Atomic::new(Node {
            mark: AtomicBool::default(),
            val: NodeType::Head,
            next: tail,
        });
        Self { head }
    }

    fn find<'a>(&self, key: u64, guard: &'a Guard) -> FindResult<'a, T> {
        loop {
            let (left, left_next, right) = {
                let mut curr = &self.head;
                let (mut left, mut left_next) = {
                    let curr_node =
                        unsafe { curr.load(Ordering::Acquire, guard).as_ref() }.unwrap();
                    let next_node_ptr = curr_node.next.load(Ordering::Relaxed, guard);
                    (curr.load(Ordering::Relaxed, guard), next_node_ptr)
                };

                loop {
                    let curr_ptr = curr.load(Ordering::Acquire, guard);
                    let curr_node = unsafe { curr_ptr.as_ref() }.unwrap();
                    let next_ptr = curr_node.next.load(Ordering::Relaxed, guard);
                    let is_mark = curr_node.is_marked();

                    match &curr_node.val {
                        NodeType::Tail => {
                            break (left, left_next, curr_ptr);
                        }
                        NodeType::Elem {
                            key: node_key,
                            value,
                        } if *node_key >= key => {
                            if is_mark {
                                curr = &curr_node.next;
                            } else {
                                break (left, left_next, curr_ptr);
                            }
                        }
                        _ => {
                            if !is_mark {
                                left = curr_ptr;
                                left_next = next_ptr;
                            }
                            curr = &curr_node.next;
                        }
                    }
                }
            };

            let right_node = unsafe { right.as_ref() }.unwrap();
            let left_node = unsafe { left.as_ref() }.unwrap();

            if left_next == right {
                match &right_node.val {
                    NodeType::Head | NodeType::Elem { key: _, value: _ }
                        if right_node.is_marked() =>
                    {
                        continue;
                    }
                    NodeType::Tail => {
                        break FindResult::Tail {
                            curr: left,
                            tail: right,
                        };
                    }
                    NodeType::Head | NodeType::Elem { key: _, value: _ } => {
                        break FindResult::Ok { left, right };
                    }
                }
            }

            if left_node
                .next
                .compare_exchange(left_next, right, Ordering::AcqRel, Ordering::Relaxed, guard)
                .is_ok()
            {
                let mut to_be_destroy = left_next;
                while !to_be_destroy.is_null() && to_be_destroy != right {
                    let next = unsafe { to_be_destroy.as_ref() }
                        .unwrap()
                        .next
                        .load(Ordering::Relaxed, guard);
                    unsafe { guard.defer_destroy(to_be_destroy) };
                    to_be_destroy = next;
                }

                match &right_node.val {
                    NodeType::Head | NodeType::Elem { key: _, value: _ }
                        if right_node.is_marked() =>
                    {
                        continue;
                    }
                    NodeType::Tail if left_node.is_marked() => continue,

                    NodeType::Tail => {
                        break FindResult::Tail {
                            curr: left,
                            tail: right,
                        };
                    }
                    NodeType::Head | NodeType::Elem { key: _, value: _ } => {
                        break FindResult::Ok { left, right };
                    }
                }
            }
        }
    }

    pub fn iter<'a>(&self, guard: &'a Guard) -> Iter<'a, T> {
        let head_node = unsafe { self.head.load(Ordering::Relaxed, guard).as_ref() }.unwrap();
        Iter {
            guard,
            curr: head_node.next.load(Ordering::Relaxed, guard),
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
        let guard = &epoch::pin();
        let mut curr = self.head.load(Ordering::Relaxed, guard);

        while !curr.is_null() {
            let curr_node = unsafe { curr.as_ref() }.unwrap();
            let destroy = curr;
            curr = curr_node.next.load(Ordering::Relaxed, guard);
            unsafe { guard.defer_destroy(destroy) };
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
            mark: AtomicBool::default(),
            val: NodeType::Elem { key: k, value: v },
            next: Atomic::null(),
        });

        loop {
            let (curr, curr_next) = match self.find(k, guard) {
                FindResult::Ok { left, right } => {
                    let right_node = unsafe { right.as_ref() }.unwrap();

                    if let NodeType::Elem { key, value: _ } = &right_node.val {
                        match key.cmp(&k) {
                            std::cmp::Ordering::Equal => {
                                return Err(LLError(ErrorKind::Duplicate(k)));
                            }
                            _ => (left, right),
                        }
                    } else {
                        panic!("This shouldn't happened");
                    }
                }
                FindResult::Tail { curr, tail } => (curr, tail),
            };

            let curr_node = unsafe { curr.as_ref() }.unwrap();
            new_node.next.store(curr_next, Ordering::Release);

            match curr_node.next.compare_exchange(
                curr_next,
                new_node,
                Ordering::Acquire,
                Ordering::Relaxed,
                guard,
            ) {
                Ok(_) => break Ok(()),
                Err(e) => new_node = e.new,
            }
        }
    }

    fn update(&self, k: u64, _v: T) -> Result<(), LLError> {
        self.search(k).map(|_| ())
    }

    fn search(&self, k: u64) -> Result<T, LLError> {
        let guard = &epoch::pin();
        let FindResult::Ok { left: _, right } = self.find(k, guard) else {
            return Err(LLError::new(ErrorKind::NotFound(k)));
        };
        let right_node = unsafe { right.as_ref() }.unwrap();
        match &right_node.val {
            NodeType::Elem { key, value } if *key == k => Ok(value.clone()),
            NodeType::Head | NodeType::Elem { key: _, value: _ } => {
                Err(LLError::new(ErrorKind::NotFound(k)))
            }
            NodeType::Tail => panic!(""),
        }
    }

    fn delete(&self, k: u64) -> Result<(), LLError> {
        let guard = &epoch::pin();
        let (left, right, right_next) = loop {
            let FindResult::Ok { left, right } = self.find(k, guard) else {
                return Err(LLError(ErrorKind::NotFound(k)));
            };
            let right_node = unsafe { right.as_ref() }.unwrap();

            match &right_node.val {
                NodeType::Elem { key, value } if *key != k => {
                    return Err(LLError(ErrorKind::NotFound(k)));
                }
                NodeType::Head | NodeType::Elem { key: _, value: _ } => (),
                NodeType::Tail => panic!("find return tail without error"),
            }

            let right_next = right_node.next.load(Ordering::Relaxed, guard);
            match right_node.try_mark() {
                Ok(_) => break (left, right, right_next),
                Err(_) => continue,
            }
        };

        let left_node = unsafe { left.as_ref() }.unwrap();
        // if delete the node successfully, free the memory
        if left_node
            .next
            .compare_exchange(
                right,
                right_next,
                Ordering::Release,
                Ordering::Relaxed,
                guard,
            )
            .is_ok()
        {
            unsafe { guard.defer_destroy(right) };
        }

        Ok(())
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
