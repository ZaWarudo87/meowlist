use plotters::prelude::*;
use std::collections::BTreeSet;
use std::env;
use std::error::Error;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;

use meowlist::bench::run_benchmark;
use meowlist::llist::ConcurrentLL;
use meowlist::llist::baseline::StdLL;
use meowlist::llist::coarse::CoarseGrainedLL;
use meowlist::llist::fine::FineGrainedLL;
use meowlist::workload::dumper::load_data;
use meowlist::workload::generator::{GeneratorConfig, generate_test_data};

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
    println!(" Logical Threads   : {} (Max Benchmark Concurrency)", logical_cores);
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
    println!("Scheduled Thread Counts: {:?}\n", thread_counts);

    let write_ratios = vec![0.1, 0.3, 0.5, 0.7, 0.9];
    let proot = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let data_dir = proot.join("test_data");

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
                op_num: 200_000,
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

    for (&write_ratio, op_data) in write_ratios.iter().zip(test_data.ops.into_iter()) {
        let read_pct = (1.0 - write_ratio) * 100.0;
        let write_pct = write_ratio * 100.0;
        println!(
            "\n==================== Ratio: {:.0}% Read / {:.0}% Write ====================",
            read_pct, write_pct
        );

        let ops = Arc::new(op_data.d);
        let mut baseline_results = Vec::new();
        let mut coarse_results = Vec::new();
        let mut fine_results = Vec::new();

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
            );
            res_baseline.print_summary();
            baseline_results.push(res_baseline.throughput_ops_sec / 1_000_000.0);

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
            );
            res_coarse.print_summary();
            coarse_results.push(res_coarse.throughput_ops_sec / 1_000_000.0);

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
            );
            res_fine.print_summary();
            fine_results.push(res_fine.throughput_ops_sec / 1_000_000.0);
        }

        let max_val = baseline_results
            .iter()
            .chain(&coarse_results)
            .chain(&fine_results)
            .cloned()
            .fold(0.0_f64, f64::max)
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
            baseline_results: &[f64],
            coarse_results: &[f64],
            fine_results: &[f64],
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

            let baseline_pts: Vec<(i32, f64)> = thread_counts
                .iter()
                .zip(baseline_results.iter())
                .map(|(&t, &ops)| (t as i32, ops))
                .collect();
            chart
                .draw_series(LineSeries::new(
                    baseline_pts.clone(),
                    ShapeStyle::from(&RED).stroke_width(2),
                ))?
                .label("Std-LinkedList + Mutex (Baseline)")
                .legend(|(x, y)| {
                    PathElement::new(vec![(x, y), (x + 20, y)], ShapeStyle::from(&RED).stroke_width(2))
                });
            chart.draw_series(
                baseline_pts
                    .into_iter()
                    .map(|pt| Circle::new(pt, 4, RED.filled())),
            )?;

            let coarse_pts: Vec<(i32, f64)> = thread_counts
                .iter()
                .zip(coarse_results.iter())
                .map(|(&t, &ops)| (t as i32, ops))
                .collect();
            chart
                .draw_series(LineSeries::new(
                    coarse_pts.clone(),
                    ShapeStyle::from(&GREEN).stroke_width(2),
                ))?
                .label("Coarse-Grained RWLock")
                .legend(|(x, y)| {
                    PathElement::new(
                        vec![(x, y), (x + 20, y)],
                        ShapeStyle::from(&GREEN).stroke_width(2),
                    )
                });
            chart.draw_series(
                coarse_pts
                    .into_iter()
                    .map(|pt| Circle::new(pt, 4, GREEN.filled())),
            )?;

            let fine_pts: Vec<(i32, f64)> = thread_counts
                .iter()
                .zip(fine_results.iter())
                .map(|(&t, &ops)| (t as i32, ops))
                .collect();
            chart
                .draw_series(LineSeries::new(
                    fine_pts.clone(),
                    ShapeStyle::from(&BLUE).stroke_width(3),
                ))?
                .label("Fine-Grained Hand-over-Hand")
                .legend(|(x, y)| {
                    PathElement::new(
                        vec![(x, y), (x + 20, y)],
                        ShapeStyle::from(&BLUE).stroke_width(3),
                    )
                });
            chart.draw_series(
                fine_pts
                    .into_iter()
                    .map(|pt| Circle::new(pt, 4, BLUE.filled())),
            )?;

            chart
                .configure_series_labels()
                .background_style(&WHITE.mix(0.85))
                .border_style(&BLACK)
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
            &baseline_results,
            &coarse_results,
            &fine_results,
        )?;
        println!("Successfully generated plot at {}!", png_path.display());

        let svg_path = plots_dir.join(format!("throughput_scaling_w{:.0}.svg", write_pct));
        render_plot(
            SVGBackend::new(&svg_path, (960, 640)).into_drawing_area(),
            max_val,
            &caption,
            &thread_counts,
            &baseline_results,
            &coarse_results,
            &fine_results,
        )?;
        println!("Successfully generated plot at {}!", svg_path.display());
    }

    Ok(())
}
