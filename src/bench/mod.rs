use hdrhistogram::Histogram;
use std::fmt;
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, Instant};

use crate::llist::ConcurrentLL;
use crate::workload::Op;

#[derive(Debug, Clone)]
pub struct BenchmarkResult {
    pub name: String,
    pub threads: usize,
    pub initialize_time: usize,
    pub initial_list_len: usize,
    pub fail_ops: usize,
    pub total_ops: usize,
    pub op_write_rate: f64,
    pub elapsed: Duration,
    pub throughput_ops_sec: f64,
    pub latency_min_ns: u64,
    pub latency_p50_ns: u64,
    pub latency_p90_ns: u64,
    pub latency_p99_ns: u64,
    pub latency_p999_ns: u64,
    pub latency_max_ns: u64,
}

impl BenchmarkResult {
    pub fn print_summary(&self) {
        println!("\n==================================================");
        println!(" Benchmark Summary: {}", self.name);
        println!("==================================================");
        println!(" Threads           : {}", self.threads);
        println!(" Total Ops         : {}", self.total_ops);
        println!(" Initialize time   : {} ms", self.initialize_time);
        println!(" Fail count        : {}", self.fail_ops);
        println!(
            " Fail rate         : {:.2} %",
            self.fail_ops as f64 / self.total_ops as f64 * 100.0
        );
        println!(
            " Total Elapsed     : {:.3?} ms",
            self.elapsed.as_secs_f64() * 1000.0
        );
        println!(
            " Throughput        : {:.2} Ops/sec",
            self.throughput_ops_sec
        );
        println!("--------------------------------------------------");
        println!(" Latency Percentiles:");
        println!(
            "   Min             : {:.2} µs",
            self.latency_min_ns as f64 / 1000.0
        );
        println!(
            "   P50 (Median)    : {:.2} µs",
            self.latency_p50_ns as f64 / 1000.0
        );
        println!(
            "   P90             : {:.2} µs",
            self.latency_p90_ns as f64 / 1000.0
        );
        println!(
            "   P99             : {:.2} µs",
            self.latency_p99_ns as f64 / 1000.0
        );
        println!(
            "   P99.9 (Tail)    : {:.2} µs",
            self.latency_p999_ns as f64 / 1000.0
        );
        println!(
            "   Max             : {:.2} µs",
            self.latency_max_ns as f64 / 1000.0
        );
        println!("==================================================\n");
    }

    pub fn to_csv_line(&self) -> String {
        format!(
            "{},{},{},{:.3},{:.2},{},{},{},{},{},{}",
            self.name,
            self.threads,
            self.total_ops,
            self.elapsed.as_secs_f64() * 1000.0,
            self.throughput_ops_sec,
            self.latency_min_ns,
            self.latency_p50_ns,
            self.latency_p90_ns,
            self.latency_p99_ns,
            self.latency_p999_ns,
            self.latency_max_ns
        )
    }

    pub fn csv_header() -> &'static str {
        "name,threads,total_ops,elapsed_ms,throughput_ops_sec,min_ns,p50_ns,p90_ns,p99_ns,p999_ns,max_ns"
    }
}

impl fmt::Display for BenchmarkResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "[{}] {} threads | {:.2} Ops/sec | P50: {:.2}µs | P99: {:.2}µs",
            self.name,
            self.threads,
            self.throughput_ops_sec,
            self.latency_p50_ns as f64 / 1000.0,
            self.latency_p99_ns as f64 / 1000.0
        )
    }
}

pub fn run_benchmark<L, F, R>(
    make_list: F,
    ops: Arc<Vec<Op>>,
    threads: usize,
    initial_list_len: usize,
) -> BenchmarkResult
where
    L: ConcurrentLL<u64, R> + 'static,
    F: FnOnce() -> L,
    R: std::error::Error + 'static,
{
    let total_ops = ops.len();
    let write_ops = total_ops
        - ops.iter().fold(
            0,
            |cnt, op| {
                if let Op::Search(_) = op { cnt + 1 } else { cnt }
            },
        );

    let op_write_rate = write_ops as f64 / total_ops as f64;
    assert!(total_ops > 0, "Op trace cannot be empty!");
    assert!(threads > 0, "Thread count must be at least 1!");

    let start = Instant::now();
    let list = Arc::new(make_list());
    let end = Instant::now();

    let initial_time = end.duration_since(start).as_millis() as _;
    let mut fail_ops = 0;

    let barrier = Arc::new(Barrier::new(threads + 1));
    let chunk_size = total_ops / threads;
    let mut handles = Vec::with_capacity(threads);

    for t_id in 0..threads {
        let list = Arc::clone(&list);
        let ops = Arc::clone(&ops);
        let barrier = Arc::clone(&barrier);

        let start_idx = t_id * chunk_size;
        let end_idx = if t_id == threads - 1 {
            total_ops
        } else {
            (t_id + 1) * chunk_size
        };

        let handle = thread::spawn(move || {
            let mut hist = Histogram::<u64>::new_with_bounds(1, 10_000_000_000, 3)
                .expect("Failed to initialize hdrhistogram");
            let mut fail_cnt = 0usize;
            barrier.wait();

            for i in start_idx..end_idx {
                let op = &ops[i];
                let op_start = Instant::now();

                let is_succ = match op {
                    Op::Search(key) => list.search(*key).is_ok(),
                    Op::Update(key, value) => list.update(*key, *value).is_ok(),
                    Op::Insert(key, value) => list.insert(*key, *value).is_ok(),
                    Op::Delete(key) => list.delete(*key).is_ok(),
                };
                fail_cnt += if is_succ { 0 } else { 1 };

                let elapsed_ns = op_start.elapsed().as_nanos() as u64;
                let _ = hist.record(elapsed_ns.min(9_999_999_999));
            }

            (hist, fail_cnt)
        });

        handles.push(handle);
    }

    barrier.wait();
    let global_start = Instant::now();

    let mut combined_hist = Histogram::<u64>::new_with_bounds(1, 10_000_000_000, 3)
        .expect("Failed to initialize combined histogram");

    for handle in handles {
        let thread_hist = handle.join().expect("Worker thread panicked!");
        combined_hist
            .add(thread_hist.0)
            .expect("Failed to merge thread latency histograms");
        fail_ops += thread_hist.1;
    }

    let elapsed = global_start.elapsed();
    let throughput_ops_sec = (total_ops as f64) / elapsed.as_secs_f64();

    BenchmarkResult {
        name: list.name().to_string(),
        threads,
        total_ops,
        op_write_rate,
        elapsed,
        initialize_time: initial_time,
        fail_ops,
        initial_list_len,
        throughput_ops_sec,
        latency_min_ns: combined_hist.min(),
        latency_p50_ns: combined_hist.value_at_quantile(0.50),
        latency_p90_ns: combined_hist.value_at_quantile(0.90),
        latency_p99_ns: combined_hist.value_at_quantile(0.99),
        latency_p999_ns: combined_hist.value_at_quantile(0.999),
        latency_max_ns: combined_hist.max(),
    }
}

pub fn run_benchmark_default<L, R>(
    ops: Arc<Vec<Op>>,
    threads: usize,
    initial_list_len: usize,
) -> BenchmarkResult
where
    L: ConcurrentLL<u64, R> + Default + 'static,
    R: std::error::Error + 'static,
{
    run_benchmark(L::default, ops, threads, initial_list_len)
}
