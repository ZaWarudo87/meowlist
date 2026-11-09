use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use super::Op;

pub enum Distribution {
    Uniform,
    Zipfian,
}

pub fn generate_workload(
    count: usize,
    read_ratio: f64,
    insert_ratio: f64,
    key_range: u64,
    dist: Distribution,
) -> Vec<Op> {
    let mut ops = Vec::with_capacity(count);

    for i in 0..count {
        let rand_val = simple_rand(i as u64) as f64 / u64::MAX as f64;
        let key = match dist {
            Distribution::Uniform => simple_rand((i + 100) as u64) % key_range,
            Distribution::Zipfian => apply_zipfian(i as u64, key_range),
        };

        if rand_val < read_ratio {
            ops.push(Op::Search(key));
        } else if rand_val < read_ratio + insert_ratio {
            ops.push(Op::Insert(key, key));
        } else {
            ops.push(Op::Delete(key));
        }
    }

    ops
}

fn apply_zipfian(i: u64, key_range: u64) -> u64 {
    let rand = simple_rand(i);
    if rand % 100 < 80 {
        rand % (key_range / 5 + 1)
    } else {
        rand % key_range
    }
}

fn simple_rand(seed: u64) -> u64 {
    let mut hasher = DefaultHasher::new();
    seed.hash(&mut hasher);
    hasher.finish()
}
