use std::error::Error;

pub trait ConcurrentLL<T, R: Error>: Send + Sync {
    fn insert(&self, k: u64, v: T) -> Result<(), R>;
    fn update(&self, k: u64, v: T) -> Result<(), R>;
    fn search(&self, k: u64) -> Result<T, R>;
    fn delete(&self, k: u64) -> Result<(), R>;
    fn name(&self) -> &'static str;
}
pub mod baseline;
