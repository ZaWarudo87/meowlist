# meowlist

**M**ulti-threaded **E**xecution **O**n **W**rite-heavy sorted concurrent linked lists, implemented in Rust.

`meowlist` provides a unified `ConcurrentLL<T, R>` interface with 7 implementations spanning 4 synchronization strategies + 2 `SeqCst` memory-ordering variants + 1 `std::collections::LinkedList` x Mutex baseline, along with benchmarking, workload generation, latency histogram collection, and basic memory-safety verification tools.

---

## Implementations

Every implementation stores unique `u64` keys sorted in ascending order and implements `ConcurrentLL<T, R: Error>: Send + Sync` (`search`, `insert`, `update`, `delete`, `name`). Except for `StdLL`, all implementations use head and tail sentinel nodes.

| Feature Flag | Struct | Default? | Traversal / Read | Modification & Reclamation |
| :--- | :--- | :---: | :--- | :--- |
| `baseline` | `StdLL` | No | Global `Mutex` (`std::collections::LinkedList`) | Global `Mutex`; doubly-linked std list |
| `coarse` | `CoarseGrainedLL<T>` | Yes | Global `RwLock` read lock | Global `RwLock` write lock; `Box` |
| `fine` | `FineGrainedLL<T>` | Yes | Hand-over-hand per-node `Mutex` (64B aligned) | Adjacent node locks; `Box` |
| `lazy` | `LazyList<T>` | Yes | Lock-free `Acquire` loads (`crossbeam-epoch`) | Per-node spin lock + validation; EBR |
| `lazy_seqcst` | `LazyListSeqCst<T>` | No | Lock-free `SeqCst` loads (`crossbeam-epoch`) | Per-node spin lock + validation; EBR |
| `harris` | `HarrisLinkedList<T>` | Yes | Atomic pointer reads + helping cleanup | CAS + pointer tagging; EBR |
| `harris_seqcst` | `HarrisLinkedListSeqCst<T>` | No | `SeqCst` reads + helping cleanup | `SeqCst` CAS + pointer tagging; EBR |

> **Notes**
> - `LazyList` is *not* lock-free overall: reads are lock-free, but writers acquire local spin locks on the affected nodes.
> - `HarrisLinkedList` uses non-blocking CAS and Crossbeam Epoch-Based Reclamation (`epoch::pin` + `defer_destroy`). Full formal linearizability verification across all interleaved operations (e.g., concurrent `update` and `delete`) has not yet been completed.
> - The `*_seqcst` variants mirror the `Acquire`/`Release`/`AcqRel` (`AR`) implementations with atomic operations upgraded to `SeqCst` to isolate memory-ordering effects.

![Lock scope comparison across Mutex, RWLock, and Fine-Grained locking](https://raw.githubusercontent.com/ZaWarudo87/meowlist/v0.1.0/docs/figs/lock_scope.svg)

![Lazy List delete and deferred EBR reclamation](https://raw.githubusercontent.com/ZaWarudo87/meowlist/v0.1.0/docs/figs/lazy_ebr.svg)

---

## Usage

### As a Library

By default, `meowlist` enables `coarse`, `fine`, `lazy`, and `harris`.

In `Cargo.toml`:
```toml
# Default features (coarse, fine, lazy, harris)
[dependencies]
meowlist = { git = "[https://github.com/ZaWarudo87/meowlist](https://github.com/ZaWarudo87/meowlist)" }

# Or pick only what you need (e.g., Harris lock-free list only)
[dependencies]
meowlist = { git = "[https://github.com/ZaWarudo87/meowlist](https://github.com/ZaWarudo87/meowlist)", default-features = false, features = ["harris"] }
```

In your Rust program:
```rust
use meowlist::llist::{
    ConcurrentLL,
    harris_lock_free_list::HarrisLinkedList,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let list = HarrisLinkedList::<u64>::new();
    list.insert(10, 42)?;
    assert_eq!(list.search(10)?, 42);
    list.update(10, 99)?;
    list.delete(10)?;
    Ok(())
}
```

### Running Binaries

The `bench-tools` feature is **off by default** and enables all seven list implementations alongside workload generation, benchmarking, plotting, and Parquet analysis tools.

```sh
# Run the main benchmark suite & generate plots
cargo run --release --features bench-tools --bin meowlist

# Generate workload traces
cargo run --release --features bench-tools --bin data_gen

# Analyze Parquet benchmark results
cargo run --release --features bench-tools --bin data_analysis

# Run the basic multi-threaded sanity / memory-reclamation verifier
# (requires `lazy` and `harris`, both enabled by default)
cargo run --release --bin mem-test
```

> Running `cargo run --release` without `--features bench-tools` will intentionally prompt you to enable `bench-tools` so library consumers do not pull in benchmark dependencies.

---

## Benchmark Summary

### Experimental Setup

| Parameter | Setting |
| :--- | :--- |
| CPU / Architecture | AMD EPYC 9965 (x86-64), up to 240 threads tested |
| Initial list length ($N$) | `2K`, `10K`, `50K` nodes |
| Thread counts ($T$) | `1`, `2`, `4`, `8`, `16`, `32`, `64`, `128`, `240` |
| Write ratios ($W$) | `1%`, `10%`, `20%`, `30%`, `50%`, `90%` (\~80% Update, \~10% Insert, \~10% Delete among writes) |
| Total operations ($M$) | `200,000` per run (same trace shared across implementations per $(N, W)$) |
| Repetitions | `10` runs per configuration (reported metric: median throughput) |
| Total runs | `8,100` (5 basic strategies) / `11,340` (including both `SeqCst` variants) |

### Key Findings

#### 1. Strong Scaling ($N = 50\text{K}$, 200K ops)

At 2+ threads, `LazyList` and `HarrisLinkedList` consistently deliver the highest throughput under both read-heavy and write-heavy workloads:

* **1% write, 240 threads:** Lazy reaches **622K ops/s** (136.8× vs. 1T) and Harris reaches **564K ops/s** (129.6× vs. 1T). RWLock tops out at **194K ops/s** (with a dip from 169K at 64T to 142K at 128T), while Mutex stays flat around **4.3K–5.6K ops/s**.
* **90% write, 240 threads:** Lazy reaches **433K ops/s** (107.1× vs. 1T) and Harris reaches **398K ops/s** (109.0× vs. 1T). Fine-grained reaches **49.9K ops/s**, while RWLock collapses to **2.6K ops/s** due to exclusive write locking.

| N = 50K, 1% write (read-heavy) | N = 50K, 90% write (write-heavy) |
| :---: | :---: |
| ![Strong scaling at N=50K, 1% write](https://raw.githubusercontent.com/ZaWarudo87/meowlist/v0.1.0/docs/figs/scaling_read.svg) | ![Strong scaling at N=50K, 90% write](https://raw.githubusercontent.com/ZaWarudo87/meowlist/v0.1.0/docs/figs/scaling_write.svg) |

#### 2. Best Strategy Across All 162 Configurations (5 Basic Variants)

| Strategy | `2K` | `10K` | `50K` | Total Wins |
| :--- | :---: | :---: | :---: | :---: |
| `StdLL` (Mutex) | 0 | 0 | 1 | 1 |
| `CoarseGrainedLL` (RWLock) | 7 | 8 | 0 | 15 |
| `FineGrainedLL` (Fine) | 0 | 0 | 2 | 2 |
| `LazyList` (Lazy) | 7 | 7 | 33 | 47 |
| `HarrisLinkedList` (Harris) | 40 | 39 | 18 | 97 |
| **Total** | **54** | **54** | **54** | **162** |

* Across the **144 multi-threaded configurations** ($T \ge 2$), **141 are won by either Harris (97) or Lazy (44)**. Harris dominates short and medium lists (`2K`, `10K`), whereas Lazy wins the majority of `50K` runs (33/54).
* The only 3 multi-threaded RWLock wins occur at low write contention (`1% write`: `2K/2T`, `10K/4T`, and `10K/8T`). At `10K`, `1% write`, RWLock reaches **211.6K** (4T) and **380.8K ops/s** (8T), slightly ahead of Harris (**191.6K** and **366.7K**), before falling behind at 16T+.
* Mutex (1 win at `50K/1T/1% write`, ~5.1K ops/s) and Fine-grained (2 wins at `50K/1T`, 50% and 90% write) only lead in single-threaded runs.

![Throughput at N=10K, 1% write (log scale)](https://raw.githubusercontent.com/ZaWarudo87/meowlist/v0.1.0/docs/figs/10k_read.svg)

#### 3. Impact of Initial List Length ($T = 16$, 1% write, 200K ops)

Throughput drops sharply across all five strategies as list length increases due to $O(N)$ traversal and pointer chasing: Harris falls from **4.49M ops/s** (`2K`) to **64.1K ops/s** (`50K`, ~70× drop), and Lazy falls from **4.11M ops/s** (`2K`) to **53.6K ops/s** (`50K`).

![Effect of initial list length at 16 threads, 1% write](https://raw.githubusercontent.com/ZaWarudo87/meowlist/v0.1.0/docs/figs/length_impact.svg)

#### 4. Tail Latency & `SeqCst` vs. Acquire/Release

* **Median P99 latency (`10K`, `16T`, `1% write`):** Harris **43.2 µs**, Lazy **49.5 µs**, RWLock **94.7 µs**, Mutex **8.42 ms**.
* **`SeqCst` vs. `AR` (`162` matched configs):**

| Metric | `LazyList` | `HarrisLinkedList` |
| :--- | :---: | :---: |
| `SeqCst` faster | `72 / 162` | `82 / 162` |
| Median `SC / AR` throughput ratio | `0.987×` | `1.000×` |
| Ratio range | `0.678–1.780×` | `0.668–1.459×` |

Overall, `SeqCst` shows no systematic speedup or slowdown over `AR` on x86-64, though individual points vary (e.g., Lazy at `50K`, `64T`: `SeqCst` hits ~399K vs. AR ~224K at `90% write`, but ~214K vs. ~302K at `1% write`).

### Known Limitations

* The `Mutex` baseline wraps `std::collections::LinkedList` (doubly-linked), whereas the other four are custom singly-linked lists with different node layouts and allocation patterns.
* The workload generator uses list index (`idx`) as the operation key, so concurrent inserts/deletes can produce `Err` responses (fail rates at `16T, 1% write` are roughly `5.0%`, `1.2%`, and `0.3%` for `2K`, `10K`, and `50K`). Error counts are not CAS retry counts.
* No CPU affinity, NUMA pinning, CPU frequency logs, or hardware cache-miss counters were recorded, and the benchmark order was fixed per repetition.
* Global timing starts after the main thread releases the `Barrier` and includes thread `join` and HDR histogram merging overhead.
* Formal linearizability verification (especially around `unsafe` pointers and interleaved `update`/`delete`) and fixed-seed workload generation remain future work.

---

## Project Structure

```sh
.
└── src
    ├── bench               # benchmark runner
    │   └── mod.rs          # main benchmark harness (Barrier + hdrhistogram)
    ├── bin                 # CLI tools / verifier
    │   ├── data_analysis   # Parquet reader & analyzer
    │   │   └── main.rs
    │   ├── data_gen        # workload trace generator
    │   │   ├── args_parser.rs
    │   │   └── main.rs
    │   └── mem-test        # basic concurrent memory-reclamation verifier
    │       └── main.rs
    ├── lib.rs              # crate module exporter
    ├── llist               # concurrent linked list implementations
    │   ├── baseline.rs
    │   ├── coarse.rs
    │   ├── fine.rs
    │   ├── harris_lock_free_list.rs
    │   ├── harris_lock_free_list_seqcst.rs
    │   ├── lazy_list.rs
    │   ├── lazy_list_seqcst.rs
    │   └── mod.rs          # ConcurrentLL trait & LLError definition
    ├── main.rs             # run benchmarks & draw thread speedup figures
    └── workload            # workload generation & serialization
        ├── dumper.rs
        ├── generator.rs
        ├── mod.rs          # interface definitions
        └── synth.rs        # synthetic workload generator
```

---

## Contributing

To add a new concurrent linked list implementation:

1. Create `src/llist/<impl_name>.rs` and implement `ConcurrentLL<T, LLError>` (or `ConcurrentLL<T, R>` for a custom error type `R: Error`).
2. Declare the module in `src/llist/mod.rs` behind a matching feature guard:
   ```rust
   #[cfg(feature = "<impl_name>")]
   pub mod <impl_name>;
   ```
3. Add `<impl_name>` under `[features]` in `Cargo.toml` (and add it to `bench-tools` if you want to include it in `src/main.rs`).
4. Wire it into `src/main.rs` (following `StdLL` / `LazyList` / `HarrisLinkedList`) to benchmark it against the existing implementations.

Please make sure the implementations are memory-safe, which means no memory leakage would happen.

### Feature Checks

Please make sure your features can pass the checks and work correctly.

```sh
# Check a single implementation without default or benchmark deps
cargo check --no-default-features --features [your feature]

# Check everything including benchmark & analysis tools
cargo check --features bench-tools
```

---

## References

Key references inspiring the implementations and methodology:
* Courtois et al. (1971) — Readers–Writers synchronization
* Herlihy & Wing (1990) — Linearizability
* Harris (2001) — Pragmatic implementation of non-blocking linked-lists
* Michael (2002) — High performance dynamic lock-free hash tables and list-based sets
* Michael (2004) — Hazard Pointers
* Heller et al. (2006) — A lazy concurrent list-based set algorithm
