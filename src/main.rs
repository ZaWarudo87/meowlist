use plotters::prelude::*;
use std::env;
use std::error::Error;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use meowlist::bench::run_benchmark;
use meowlist::llist::baseline::StdLL;
use meowlist::llist::coarse::CoarseGrainedLL;
use meowlist::llist::fine::FineGrainedLL;
use meowlist::workload::synth::{generate_workload, Distribution};

fn main() -> Result<(), Box<dyn Error>> {
    println!("=== Running Benchmarks & Generating Performance Plots ===");
    let thread_counts = vec![1, 2, 4, 8];
    let total_ops = 1_000_000;
    let key_range = 100_000;
    let proot = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let data_dir = proot.join("test_data");
    fs::create_dir_all(&data_dir)?;
    let ops = Arc::new(generate_workload(total_ops, 0.5, 0.5, key_range, Distribution::Zipfian));

    let plots_dir = proot.join("plots");
    fs::create_dir_all(&plots_dir)?;
    let plot_file_path = plots_dir.join("throughput_scaling.svg");

    let mut baseline_results = Vec::new();
    let mut coarse_results = Vec::new();
    let mut fine_results = Vec::new();

    for &t in &thread_counts {
        println!("Benchmarking with {} threads...", t);

        let res_baseline = run_benchmark(StdLL::new, Arc::clone(&ops), t);
        res_baseline.print_summary();
        baseline_results.push(res_baseline.throughput_ops_sec / 1_000_000.0);

        let res_coarse = run_benchmark(CoarseGrainedLL::<u64>::new, Arc::clone(&ops), t);
        res_coarse.print_summary();
        coarse_results.push(res_coarse.throughput_ops_sec / 1_000_000.0);

        let res_fine = run_benchmark(FineGrainedLL::<u64>::new, Arc::clone(&ops), t);
        res_fine.print_summary();
        fine_results.push(res_fine.throughput_ops_sec / 1_000_000.0);
    }

    let canvas = SVGBackend::new(&plot_file_path, (800, 600)).into_drawing_area();
    canvas.fill(&WHITE)?;
    let max_val = baseline_results
        .iter()
        .chain(&coarse_results)
        .chain(&fine_results)
        .cloned()
        .fold(0.0_f64, f64::max)
        .max(0.05)
        * 1.2;

    let mut chart = ChartBuilder::on(&canvas)
        .caption("Strong Scaling: Throughput vs. Threads (10% R / 90% W)", ("sans-serif", 24).into_font())
        .margin(20)
        .x_label_area_size(40)
        .y_label_area_size(60)
        .build_cartesian_2d((0i32..9i32).with_key_points(vec![1, 2, 4, 8]), 0.0..max_val)?;

    chart.configure_mesh()
        .x_desc("Number of Threads")
        .y_desc("Throughput (M Ops/sec)")
        .draw()?;

    chart.draw_series(LineSeries::new(
            thread_counts.iter().zip(baseline_results.iter()).map(|(&t, &ops)| (t as i32, ops)),
            ShapeStyle::from(&RED).stroke_width(2),
        ))?
        .label("Std-LinkedList + Mutex (Baseline)")
        .legend(|(x, y)| PathElement::new(vec![(x, y), (x + 20, y)], ShapeStyle::from(&RED).stroke_width(2)));

    chart.draw_series(LineSeries::new(
            thread_counts.iter().zip(coarse_results.iter()).map(|(&t, &ops)| (t as i32, ops)),
            ShapeStyle::from(&GREEN).stroke_width(2),
        ))?
        .label("Coarse-Grained RWLock")
        .legend(|(x, y)| PathElement::new(vec![(x, y), (x + 20, y)], ShapeStyle::from(&GREEN).stroke_width(2)));

    chart.draw_series(LineSeries::new(
            thread_counts.iter().zip(fine_results.iter()).map(|(&t, &ops)| (t as i32, ops)),
            ShapeStyle::from(&BLUE).stroke_width(3),
        ))?
        .label("Fine-Grained Hand-over-Hand")
        .legend(|(x, y)| PathElement::new(vec![(x, y), (x + 20, y)], ShapeStyle::from(&BLUE).stroke_width(3)));

    chart.configure_series_labels()
        .background_style(&WHITE.mix(0.8))
        .border_style(&BLACK)
        .position(SeriesLabelPosition::UpperLeft)
        .draw()?;

    canvas.present()?;
    println!("Successfully generated plot at {}!", plot_file_path.display());
    Ok(())
}
