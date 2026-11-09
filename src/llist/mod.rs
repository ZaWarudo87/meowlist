pub trait ConcurrentLL: Send + Sync {
    fn insert(&self, k: u64, v: u64) -> bool;
    fn update(&self, k: u64, v: u64) -> bool;
    fn search(&self, k: u64) -> bool;
    fn delete(&self, k: u64) -> bool;
    fn name(&self) -> &'static str;
}
pub mod baseline;
