pub mod synth;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Search(u64),
    Insert(u64, u64),
    Delete(u64),
}

impl Op {
    pub fn key(&self) -> u64 {
        match *self {
            Op::Search(k) =>k,
            Op::Insert(k, _) =>k,
            Op::Delete(k) =>k,
        }
    }
}
