use serde::{Deserialize, Serialize};

pub mod dumper;
pub mod generator;
pub mod synth;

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

