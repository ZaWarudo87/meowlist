use serde::{Deserialize, Serialize};

pub mod dumper;
pub mod generator;
pub mod synth;

use crate::llist::ConcurrentLL;

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
pub enum Op {
    Search(u64),
    Update(u64, u64),
    Insert(u64, u64),
    Delete(u64),
}

impl Op {
    pub fn key(&self) -> u64 {
        match *self {
            Op::Search(k) =>k,
            Op::Update(k, _) =>k,
            Op::Insert(k, _) =>k,
            Op::Delete(k) =>k,
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Default, Clone, PartialEq, Eq)]
pub struct OpData {
    pub d: Vec<Op>,
}

#[derive(Debug, Serialize, Deserialize, Default, Copy, Clone)]
pub struct Elem {
    id: u64,
    value: i64,
}

impl PartialEq for Elem {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for Elem {}

impl Elem {
    pub fn new(id: u64, value: i64) -> Self {
        Self { id, value }
    }

    pub fn get_value(&self) -> u64 {
        self.value as u64
    }

    pub fn update_value(&mut self, value: i64) {
        self.value = value;
    }

    pub fn get_id(&self) -> u64 {
        self.id
    }
}

#[derive(Debug, Serialize, Deserialize, Default, Clone)]
pub struct InitData {
    pub d: Vec<Elem>,
}

#[cfg(feature = "lazy")]
impl<'a> FromIterator<&'a Elem> for crate::llist::lazy_list::LazyList<u64> {
    fn from_iter<I>(iter: I) -> Self
    where
        I: IntoIterator<Item = &'a Elem>,
    {
        use crate::llist::ConcurrentLL;
        let list = Self::new();
        for e in iter {
            list.insert(e.get_id(), e.get_value()).unwrap();
        }
        list
    }
}

#[cfg(feature = "lazy_seqcst")]
impl<'a> FromIterator<&'a Elem> for crate::llist::lazy_list_seqcst::LazyListSeqCst<u64> {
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

#[cfg(feature = "harris")]
impl<'a> FromIterator<&'a Elem> for crate::llist::harris_lock_free_list::HarrisLinkedList<u64> {
    fn from_iter<I: IntoIterator<Item = &'a Elem>>(iter: I) -> Self {
        let list = Self::new();

        for e in iter {
            list.insert(e.get_id(), e.get_value()).unwrap();
        }
        list
    }
}

#[cfg(feature = "harris_seqcst")]
impl<'a> FromIterator<&'a Elem> for crate::llist::harris_lock_free_list_seqcst::HarrisLinkedListSeqCst<u64> {
    fn from_iter<I: IntoIterator<Item = &'a Elem>>(iter: I) -> Self {
        let list = Self::new();

        for e in iter {
            list.insert(e.get_id(), e.get_value()).unwrap();
        }
        list
    }
}
