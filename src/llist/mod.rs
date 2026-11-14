use std::error::Error;

pub trait ConcurrentLL<T, R: Error>: Send + Sync {
    fn insert(&self, k: u64, v: u64) -> Result<(), R>;
    fn update(&self, k: u64, v: u64) -> Result<(), R>;
    fn search(&self, k: u64) -> Result<T, R>;
    fn delete(&self, k: u64) -> Result<(), R>;
    fn name(&self) -> &'static str;
}
pub mod baseline;
