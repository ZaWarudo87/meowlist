use std::env;
use std::str::FromStr;
use std::sync::Arc;

use meowlist::bench::run_benchmark;
use meowlist::llist::baseline::StdLL;
use meowlist::workload::synth::{generate_workload, Distribution};

#[cfg(test)]
use std::error::Error;
#[cfg(test)]
use data_generation::{TestData, load_data};

fn main() {
    let argv: Vec<String> = env::args().collect();
    if argv.len() != 2 {
        eprintln!("Usage: cargo run -- [num_of_threads]");
        return
    }
    let threads = match usize::from_str(&argv[1]) {
        Ok(n) if n > 0 => n,
        _ => {
            eprintln!("Error: num_of_threads must be a positive integer!");
            return;
        }
    };

    println!("=== Meowlist Performance Benchmark ===");
    let total_ops = 1_000_000;
    // 10% read, 90% write, 80/20 hotspot
    let ops = Arc::new(generate_workload(total_ops, 0.1, 0.9, 100_000, Distribution::Zipfian));

    let baseline_list = Arc::new(StdLL::new());
    println!("\n[1/2] Running Baseline Benchmark...");
    let res_baseline = run_benchmark(baseline_list, Arc::clone(&ops), threads);
    res_baseline.print_summary();

    println!("\n[2/2] Running meowlist Benchmark... (skip)");
    let res_meow = res_baseline.clone();

    let speedup = res_meow.throughput_ops_sec / res_baseline.throughput_ops_sec;
    println!("--------------------------------------------------");
    println!(">>> Performance Speedup: {:.2}x <<<", speedup);
    println!("--------------------------------------------------");
}

#[test]
fn data_gen() -> Result<(), Box<dyn Error>> {
    let _test_data: TestData = load_data("./data_generation/data/", vec![0.3, 0.5])?;
    Ok(())
}
