use meowlist::llist::harris_lock_free_list::HarrisLinkedList;
use meowlist::llist::lazy_list::LazyList;
use meowlist::workload::{InitData, Op};
use plotters::prelude::*;
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::{env, time};

use meowlist::bench::{BenchmarkResult, run_benchmark};
use meowlist::llist::baseline::StdLL;
use meowlist::llist::coarse::CoarseGrainedLL;
use meowlist::llist::fine::FineGrainedLL;
use meowlist::llist::{ConcurrentLL, LLError};
use meowlist::workload::dumper::load_data;
use meowlist::workload::generator::{GeneratorConfig, generate_test_data};

use chrono::prelude::*;
use polars::prelude::*;

fn detect_and_print_cpu_info() -> usize {
    let logical_cores = thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(8);

    let mut model_name = String::from("Unknown CPU");
    let mut cache_size = String::from("Unknown");
    let mut physical_ids = BTreeSet::new();

    if let Ok(cpuinfo) = fs::read_to_string("/proc/cpuinfo") {
        let mut cur_phys = None;
        let mut cur_core = None;

        for line in cpuinfo.lines() {
            if let Some((key, val)) = line.split_once(':') {
                let key = key.trim();
                let val = val.trim();
                match key {
                    "model name" if model_name == "Unknown CPU" => {
                        model_name = val.to_string();
                    }
                    "cache size" if cache_size == "Unknown" => {
                        cache_size = val.to_string();
                    }
                    "physical id" => {
                        cur_phys = val.parse::<usize>().ok();
                    }
                    "core id" => {
                        cur_core = val.parse::<usize>().ok();
                    }
                    _ => {}
                }
            } else if line.trim().is_empty() {
                if let (Some(p), Some(c)) = (cur_phys, cur_core) {
                    physical_ids.insert((p, c));
                }
                cur_phys = None;
                cur_core = None;
            }
        }
        if let (Some(p), Some(c)) = (cur_phys, cur_core) {
            physical_ids.insert((p, c));
        }
    }

    println!("==================================================");
    println!(" Hardware & CPU Information");
    println!("==================================================");
    println!(" Architecture      : {}", env::consts::ARCH);
    println!(" CPU Model         : {}", model_name);
    if !physical_ids.is_empty() {
        println!(" Physical Cores    : {}", physical_ids.len());
    }
    println!(
        " Logical Threads   : {} (Max Benchmark Concurrency)",
        logical_cores
    );
    println!(" L2/L3 Cache Size  : {}", cache_size);
    println!("==================================================\n");

    logical_cores
}

fn build_thread_counts(max_threads: usize) -> Vec<usize> {
    if max_threads <= 16 {
        (1..=max_threads).collect()
    } else {
        let mut counts = Vec::new();
        let mut t = 1;
        while t <= max_threads {
            counts.push(t);
            t *= 2;
        }
        if *counts.last().unwrap() != max_threads {
            counts.push(max_threads);
        }
        counts
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    println!("=== Running Benchmarks & Generating Performance Plots ===\n");
    let max_threads = std::cmp::min(detect_and_print_cpu_info(), 64);
    let thread_counts = build_thread_counts(max_threads);
    // let thread_counts = [1, 2, 4];
    println!("Scheduled Thread Counts: {:?}\n", thread_counts);

    // let write_ratios = vec![0.1, 0.3, 0.5, 0.7, 0.9];
    let write_ratios = vec![0.01, 0.1, 0.2, 0.3, 0.5, 0.9];
    let proot = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let data_dir = proot.join("test_data");
    let bench_res_dir = proot.join("bench_res");

    let test_data = match load_data(&data_dir, &write_ratios) {
        Ok(data) => {
            println!("Loaded existing test_data from {}...", data_dir.display());
            data
        }
        Err(_) => {
            println!("test_data missing or incomplete, generating workload data...");
            let config = GeneratorConfig {
                output_dir: data_dir.clone(),
                init_size: 2_000,
                op_num: 2_000,
                write_ratios: write_ratios.clone(),
                generate_plots: false,
            };
            generate_test_data(&config)?;
            load_data(&data_dir, &write_ratios)?
        }
    };

    let init_data = Arc::new(test_data.init_data);
    let plots_dir = proot.join("plots");
    fs::create_dir_all(&plots_dir)?;
    fs::create_dir_all(&bench_res_dir)?;

    let mut bench_results = Vec::new();

    for (&write_ratio, op_data) in write_ratios.iter().zip(test_data.ops) {
        let read_pct = (1.0 - write_ratio) * 100.0;
        let write_pct = write_ratio * 100.0;
        println!(
            "\n==================== Ratio: {:.0}% Read / {:.0}% Write ====================",
            read_pct, write_pct
        );

        let ops = Arc::new(op_data.d);
        let mut throughput_results = BTreeMap::new();
        /* let mut baseline_results = Vec::new();
        let mut coarse_results = Vec::new();
        let mut fine_results = Vec::new();
        let mut lazy_list_results = Vec::new();
        let mut harris_lock_free_results = Vec::new(); */

        for &t in &thread_counts {
            println!("Benchmarking with {} threads...", t);

            let init_clone = Arc::clone(&init_data);
            let res_baseline = run_benchmark(
                move || {
                    let list = StdLL::new();
                    for elem in &init_clone.d {
                        let _ = list.insert(elem.get_id(), elem.get_value());
                    }
                    list
                },
                Arc::clone(&ops),
                t,
                init_data.d.len(),
            );
            res_baseline.print_summary();
            let throughput = res_baseline.throughput_ops_sec / 1_000_000.0;
            // baseline_results.push(throughput);
            throughput_results
                .entry("baseline")
                .and_modify(|curr: &mut Vec<f64>| curr.push(throughput))
                .or_insert(Vec::from([throughput]));

            let init_clone = Arc::clone(&init_data);
            let res_coarse = run_benchmark(
                move || {
                    let list = CoarseGrainedLL::<u64>::new();
                    for elem in &init_clone.d {
                        let _ = list.insert(elem.get_id(), elem.get_value());
                    }
                    list
                },
                Arc::clone(&ops),
                t,
                init_data.d.len(),
            );
            res_coarse.print_summary();
            let throughput = res_coarse.throughput_ops_sec / 1_000_000.0;
            // coarse_results.push(throughput);
            throughput_results
                .entry("coarse")
                .and_modify(|curr: &mut Vec<f64>| curr.push(throughput))
                .or_insert(Vec::from([throughput]));

            let init_clone = Arc::clone(&init_data);
            let res_fine = run_benchmark(
                move || {
                    let list = FineGrainedLL::<u64>::new();
                    for elem in &init_clone.d {
                        let _ = list.insert(elem.get_id(), elem.get_value());
                    }
                    list
                },
                Arc::clone(&ops),
                t,
                init_data.d.len(),
            );
            res_fine.print_summary();
            let throughput = res_fine.throughput_ops_sec / 1_000_000.0;
            // fine_results.push(throughput);
            throughput_results
                .entry("fine")
                .and_modify(|curr: &mut Vec<f64>| curr.push(throughput))
                .or_insert(Vec::from([throughput]));

            let init_clone = init_data.clone();
            let res_lazy_list = run_benchmark(
                move || LazyList::from_iter(init_clone.d.iter()),
                ops.clone(),
                t,
                init_data.d.len(),
            );
            res_lazy_list.print_summary();
            let throughput = res_lazy_list.throughput_ops_sec / 1_000_000.0;
            // lazy_list_results.push(throughput);
            throughput_results
                .entry("lazy list")
                .and_modify(|curr: &mut Vec<f64>| curr.push(throughput))
                .or_insert(Vec::from([throughput]));

            let init_clone = init_data.clone();
            let res_harris_lock_free = run_benchmark(
                move || HarrisLinkedList::from_iter(init_clone.d.iter()),
                ops.clone(),
                t,
                init_data.d.len(),
            );
            res_harris_lock_free.print_summary();
            let throughput = res_harris_lock_free.throughput_ops_sec / 1_000_000.0;
            throughput_results
                .entry("HarrisLinkedList")
                .and_modify(|curr: &mut Vec<f64>| curr.push(throughput))
                .or_insert(Vec::from([throughput]));

            bench_results.push(res_baseline);
            bench_results.push(res_coarse);
            bench_results.push(res_fine);
            bench_results.push(res_lazy_list);
            bench_results.push(res_harris_lock_free);
        }

        let max_val = throughput_results
            .values()
            .flatten()
            .cloned()
            .reduce(f64::max)
            .unwrap()
            .max(0.05)
            * 1.25;

        let caption = format!(
            "Strong Scaling: Throughput vs. Threads ({:.0}% R / {:.0}% W)",
            read_pct, write_pct
        );

        fn render_plot<DB: DrawingBackend>(
            canvas: DrawingArea<DB, plotters::coord::Shift>,
            max_val: f64,
            caption: &str,
            thread_counts: &[usize],
            results: &BTreeMap<&str, Vec<f64>>,
            /* baseline_results: &[f64],
            coarse_results: &[f64],
            fine_results: &[f64], */
        ) -> Result<(), Box<dyn Error>>
        where
            DB::ErrorType: 'static,
        {
            canvas.fill(&WHITE)?;
            let max_threads = *thread_counts.last().unwrap_or(&1);
            let key_points: Vec<i32> = thread_counts.iter().map(|&t| t as i32).collect();
            let mut chart = ChartBuilder::on(&canvas)
                .caption(caption, ("sans-serif", 26).into_font())
                .margin(25)
                .x_label_area_size(45)
                .y_label_area_size(70)
                .build_cartesian_2d(
                    (0i32..(max_threads as i32 + 1)).with_key_points(key_points),
                    0.0..max_val,
                )?;

            chart
                .configure_mesh()
                .x_desc("Number of Threads")
                .y_desc("Throughput (M Ops/sec)")
                .draw()?;

            let len = results.len();
            // let mut colors = Vec::new();
            for (idx, (name, result)) in results.iter().enumerate() {
                let color = HSLColor(idx as f64 / len as f64, 1.0, 0.5);
                let pts: Vec<(i32, f64)> = thread_counts
                    .iter()
                    .zip(result.iter())
                    .map(|(&t, &ops)| (t as i32, ops))
                    .collect();
                chart
                    .draw_series(LineSeries::new(
                        pts.clone(),
                        ShapeStyle::from(color).stroke_width(2),
                    ))?
                    .label(*name)
                    .legend(move |(x, y)| {
                        PathElement::new(
                            vec![(x, y), (x + 20, y)],
                            ShapeStyle::from(color).stroke_width(2),
                        )
                    });
                chart.draw_series(pts.into_iter().map(|pt| Circle::new(pt, 4, RED.filled())))?;
            }

            chart
                .configure_series_labels()
                .background_style(WHITE.mix(0.85))
                .border_style(BLACK)
                .position(SeriesLabelPosition::UpperRight)
                .draw()?;

            canvas.present()?;
            Ok(())
        }

        let png_path = plots_dir.join(format!("throughput_scaling_w{:.0}.png", write_pct));
        render_plot(
            BitMapBackend::new(&png_path, (960, 640)).into_drawing_area(),
            max_val,
            &caption,
            &thread_counts,
            &throughput_results,
        )?;
        println!("Successfully generated plot at {}!", png_path.display());

        let svg_path = plots_dir.join(format!("throughput_scaling_w{:.0}.svg", write_pct));
        render_plot(
            SVGBackend::new(&svg_path, (960, 640)).into_drawing_area(),
            max_val,
            &caption,
            &thread_counts,
            &throughput_results,
        )?;
        println!("Successfully generated plot at {}!", svg_path.display());
    }

    let n = bench_results.len();
    let mut name = Vec::with_capacity(n);
    let mut threads = Vec::with_capacity(n);
    let mut initialize_time_ms = Vec::with_capacity(n);
    let mut fail_ops = Vec::with_capacity(n);
    let mut total_ops = Vec::with_capacity(n);
    let mut op_write_rate = Vec::with_capacity(n);
    let mut elapsed_ms = Vec::with_capacity(n);
    let mut throughput_ops_sec = Vec::with_capacity(n);
    let mut latency_min_ns = Vec::with_capacity(n);
    let mut latency_p50_ns = Vec::with_capacity(n);
    let mut latency_p90_ns = Vec::with_capacity(n);
    let mut latency_p99_ns = Vec::with_capacity(n);
    let mut latency_p999_ns = Vec::with_capacity(n);
    let mut latency_max_ns = Vec::with_capacity(n);
    let mut initial_list_len = Vec::with_capacity(n);

    for r in bench_results {
        name.push(r.name);
        threads.push(r.threads as u64);
        initialize_time_ms.push(r.initialize_time as u64);
        fail_ops.push(r.fail_ops as u64);
        total_ops.push(r.total_ops as u64);
        op_write_rate.push(r.op_write_rate);
        elapsed_ms.push(r.elapsed.as_micros() as u64);
        initial_list_len.push(r.initial_list_len as u64);
        throughput_ops_sec.push(r.throughput_ops_sec);
        latency_min_ns.push(r.latency_min_ns);
        latency_p50_ns.push(r.latency_p50_ns);
        latency_p90_ns.push(r.latency_p90_ns);
        latency_p99_ns.push(r.latency_p99_ns);
        latency_p999_ns.push(r.latency_p999_ns);
        latency_max_ns.push(r.latency_max_ns);
    }

    let mut df = DataFrame::new_infer_height(vec![
        Column::new("name".into(), name),
        Column::new("threads".into(), threads),
        Column::new("initialize_time_ms".into(), initialize_time_ms),
        Column::new("initialize_list_len".into(), initial_list_len),
        Column::new("fail_ops".into(), fail_ops),
        Column::new("total_ops".into(), total_ops),
        Column::new("op_write_rate".into(), op_write_rate),
        Column::new("elapsed_ms".into(), elapsed_ms),
        Column::new("throughput_ops_sec".into(), throughput_ops_sec),
        Column::new("latency_min_ns".into(), latency_min_ns),
        Column::new("latency_p50_ns".into(), latency_p50_ns),
        Column::new("latency_p90_ns".into(), latency_p90_ns),
        Column::new("latency_p99_ns".into(), latency_p99_ns),
        Column::new("latency_p999_ns".into(), latency_p999_ns),
        Column::new("latency_max_ns".into(), latency_max_ns),
    ])
    .unwrap();

    let time = chrono::Utc::now().format("%Y-%m-%d_%H-%M-%S").to_string();
    let file_name = bench_res_dir.join(format!("linked_list_test-{}.parquet", time));
    println!("Save data to {}", file_name.to_str().unwrap());
    let mut file = fs::File::create(file_name)?;
    ParquetWriter::new(&mut file).finish(&mut df)?;

    Ok(())
}
