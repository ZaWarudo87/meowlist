use std::{error::Error, fmt};

pub mod baseline;
pub mod coarse;
pub mod fine;
pub mod harris_lock_free_list;
pub mod harris_lock_free_list_seqcst;
pub mod lazy_list;
pub mod lazy_list_seqcst;

pub trait ConcurrentLL<T, R: Error>: Send + Sync {
    fn insert(&self, k: u64, v: T) -> Result<(), R>;
    fn update(&self, k: u64, v: T) -> Result<(), R>;
    fn search(&self, k: u64) -> Result<T, R>;
    fn delete(&self, k: u64) -> Result<(), R>;
    fn name(&self) -> &'static str;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LLError(pub ErrorKind);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    Duplicate(u64),
    Delete(u64),
    Update(u64),
    NotFound(u64),
}

impl LLError {
    pub fn new(kind: ErrorKind) -> Self {
        Self(kind)
    }
}

impl fmt::Display for LLError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            ErrorKind::Duplicate(key) => write!(f, "duplicate key at {key}"),
            ErrorKind::Delete(key) => write!(f, "delete error at {key}"),
            ErrorKind::Update(key) => write!(f, "update error at {key}"),
            ErrorKind::NotFound(key) => write!(f, "{key} not found"),
        }
    }
}

impl Error for LLError {}
