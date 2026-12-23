use plotters::prelude::*;
use std::collections::{BTreeMap, BTreeSet};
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
use meowlist::llist::harris_lock_free_list::HarrisLinkedList;
use meowlist::llist::harris_lock_free_list_seqcst::HarrisLinkedListSeqCst;
use meowlist::llist::lazy_list::LazyList;
use meowlist::llist::lazy_list_seqcst::LazyListSeqCst;
use meowlist::workload::dumper::load_data;
use meowlist::workload::generator::{GeneratorConfig, generate_test_data};

use serde::{self, Deserialize};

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ThreadStrategy {
    Auto,
    Manual,
}

#[derive(Debug, Clone, Deserialize)]
struct TestList {
    pub baseline: bool,
    pub fine: bool,
    pub coarse: bool,
    pub lazy_list: bool,
    pub lazy_list_seqcst: bool,
    pub harris: bool,
    pub harris_seqcst: bool,
}

#[derive(Debug, Clone, Deserialize)]
struct TestConfig {
    pub threads: Vec<usize>,
    pub write_ratios: Vec<f64>,
    pub ops_num: Vec<u64>,
    pub dataset_lens: Vec<usize>,
    pub proot: PathBuf,
    pub bench_res_dir: PathBuf,
    pub plot_dir: PathBuf,
    pub runs: usize,
    pub test_list: TestList,
}

fn parse_config(path: &PathBuf) -> TestConfig {
    #[derive(Deserialize)]
    struct TestConfigYaml {
        pub thread_strategy: ThreadStrategy,
        pub threads: Option<Vec<usize>>,
        pub write_ratios: Vec<f64>,
        pub ops_num: Option<Vec<u64>>,
        pub dataset_lens: Vec<usize>,
        pub proot: PathBuf,
        pub bench_res_dir: PathBuf,
        pub plot_dir: PathBuf,
        pub runs: usize,
        pub test_list: TestList,
    }

    let content = fs::read_to_string(path).unwrap();
    let mut config: TestConfigYaml = yaml_serde::from_str(&content).unwrap();

    let max_threads = std::cmp::min(detect_and_print_cpu_info(), 256);
    match config.thread_strategy {
        ThreadStrategy::Auto => {
            config.threads = Some(build_thread_counts(max_threads));
        }
        ThreadStrategy::Manual => {
            if config.threads.is_none() {
                panic!(
                    "Once the thread_strategy is set to manual, you must config the 'threads' field"
                );
            }
        }
    }

    match &config.ops_num {
        Some(ops_num) if ops_num.is_empty() => {
            config.ops_num = Some(config.dataset_lens.iter().map(|e| *e as u64).collect());
        }
        Some(_) => (),
        None => {
            config.ops_num = Some(config.dataset_lens.iter().map(|e| *e as u64).collect());
        }
    }

    TestConfig {
        threads: config.threads.unwrap(),
        write_ratios: config.write_ratios,
        ops_num: config.ops_num.unwrap(),
        dataset_lens: config.dataset_lens,
        proot: config.proot,
        bench_res_dir: config.bench_res_dir,
        plot_dir: config.plot_dir,
        runs: config.runs,
        test_list: config.test_list,
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args().collect();
    let (is_default_path, path) = if args.len() <= 1 {
        (true, PathBuf::from("./config.yaml"))
    } else {
        (false, PathBuf::from(&args[1]))
    };

    if let Ok(false) = fs::exists(&path) {
        if is_default_path {
            eprintln!(
                "Use 'mv config_example.yaml config.yaml' to create and customize test configuration."
            );
        } else {
            eprintln!("usage: {} [config_file]", args[0]);
        }
        return Err(format!("config file '{}' doesn't exist", path.to_string_lossy()).into());
    }

    let config = parse_config(&path);
    if config.ops_num.len() != config.dataset_lens.len() {
        return Err(format!(
            "In config file '{}' ops_num.len() != dataset_lens.len()",
            path.to_string_lossy()
        )
        .into());
    }
    println!("Test with following config: {:#?}", config);
    let test_list = config.test_list;

    println!("=== Running Benchmarks & Generating Performance Plots ===\n");
    let thread_counts = config.threads;
    println!("Scheduled Thread Counts: {:?}\n", thread_counts);

    let write_ratios = config.write_ratios;
    let ops_num = config.ops_num;
    let dataset_lens = config.dataset_lens;
    let runs = config.runs;
    let proot = config.proot;
    let bench_res_dir = proot.join(config.bench_res_dir);
    let plots_dir = proot.join(config.plot_dir);
    fs::create_dir_all(&plots_dir)?;
    fs::create_dir_all(&bench_res_dir)?;

    fn render_plot<DB: DrawingBackend>(
        canvas: DrawingArea<DB, plotters::coord::Shift>,
        max_val: f64,
        caption: &str,
        x_desc: &str,
        x_values: &[usize],
        results: &BTreeMap<&str, Vec<f64>>,
    ) -> Result<(), Box<dyn Error>>
    where
        DB::ErrorType: 'static,
    {
        canvas.fill(&WHITE)?;
        let max_x = *x_values.last().unwrap_or(&1);
        let x_end = max_x as i32 + (max_x / 10).max(1) as i32;
        let key_points: Vec<i32> = x_values.iter().map(|&x| x as i32).collect();
        let mut chart = ChartBuilder::on(&canvas)
            .caption(caption, ("sans-serif", 24).into_font())
            .margin(25)
            .x_label_area_size(45)
            .y_label_area_size(80)
            .build_cartesian_2d((0i32..x_end).with_key_points(key_points), 0.0..max_val)?;

        chart
            .configure_mesh()
            .x_desc(x_desc)
            .y_desc("Throughput (M Ops/sec)")
            .draw()?;

        let len = results.len().max(1);
        for (idx, (name, result)) in results.iter().enumerate() {
            let color = HSLColor(idx as f64 / len as f64, 0.85, 0.42);
            let pts: Vec<(i32, f64)> = x_values
                .iter()
                .zip(result.iter())
                .map(|(&x, &ops)| (x as i32, ops))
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
            chart.draw_series(pts.into_iter().map(|pt| Circle::new(pt, 4, color.filled())))?;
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

    let mut bench_results = Vec::new();
    let mut all_throughputs: BTreeMap<(usize, usize), BTreeMap<&str, Vec<f64>>> = BTreeMap::new();

    for (&dataset_len, &op_num) in dataset_lens.iter().zip(ops_num.iter()) {
        println!(
            "\n#################### Dataset Length: {} ####################",
            dataset_len
        );
        let data_dir = proot.join("test_data").join(format!("len_{}", dataset_len));

        let test_data = match load_data(&data_dir, &write_ratios) {
            Ok(data)
                if data.init_data.d.len() == dataset_len
                    && data.ops.iter().all(|o| o.d.len() == dataset_len) =>
            {
                println!("Loaded existing test_data from {}...", data_dir.display());
                data
            }
            _ => {
                println!("test_data missing or incomplete, generating workload data...");
                let config = GeneratorConfig {
                    output_dir: data_dir.clone(),
                    init_size: dataset_len as u64,
                    op_num,
                    write_ratios: write_ratios.clone(),
                    generate_plots: false,
                };
                generate_test_data(&config)?;
                load_data(&data_dir, &write_ratios)?
            }
        };

        let init_data = Arc::new(test_data.init_data);

        for (ratio_idx, (&write_ratio, op_data)) in
            write_ratios.iter().zip(test_data.ops).enumerate()
        {
            let read_pct = (1.0 - write_ratio) * 100.0;
            let write_pct = write_ratio * 100.0;
            println!(
                "\n==================== Len: {} | Ratio: {:.0}% Read / {:.0}% Write ====================",
                dataset_len, read_pct, write_pct
            );

            let ops = Arc::new(op_data.d);
            let mut throughput_results: BTreeMap<&str, Vec<f64>> = BTreeMap::new();

            for &t in &thread_counts {
                println!("Benchmarking with {} threads ({} runs)...", t, runs);

                let mut sum_baseline = 0.0;
                let mut sum_coarse = 0.0;
                let mut sum_fine = 0.0;
                let mut sum_lazy_list = 0.0;
                let mut sum_lazy_list_seqcst = 0.0;
                let mut sum_harris = 0.0;
                let mut sum_harris_seqcst = 0.0;

                for _ in 0..runs {
                    if test_list.baseline {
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
                        sum_baseline += res_baseline.throughput_ops_sec / 1_000_000.0;
                        bench_results.push(res_baseline);
                    }

                    if test_list.coarse {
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
                        sum_coarse += res_coarse.throughput_ops_sec / 1_000_000.0;
                        bench_results.push(res_coarse);
                    }

                    if test_list.fine {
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
                        sum_fine += res_fine.throughput_ops_sec / 1_000_000.0;
                        bench_results.push(res_fine);
                    }

                    if test_list.lazy_list {
                        let init_clone = init_data.clone();
                        let res_lazy_list = run_benchmark(
                            move || LazyList::from_iter(init_clone.d.iter()),
                            ops.clone(),
                            t,
                            init_data.d.len(),
                        );
                        res_lazy_list.print_summary();
                        sum_lazy_list += res_lazy_list.throughput_ops_sec / 1_000_000.0;
                        bench_results.push(res_lazy_list);
                    }

                    if test_list.lazy_list_seqcst {
                        let init_clone = init_data.clone();
                        let res_lazy_list_seqcst = run_benchmark(
                            move || LazyListSeqCst::from_iter(init_clone.d.iter()),
                            ops.clone(),
                            t,
                            init_data.d.len(),
                        );
                        res_lazy_list_seqcst.print_summary();
                        sum_lazy_list_seqcst +=
                            res_lazy_list_seqcst.throughput_ops_sec / 1_000_000.0;
                        bench_results.push(res_lazy_list_seqcst);
                    }

                    if test_list.harris {
                        let init_clone = init_data.clone();
                        let res_harris_lock_free = run_benchmark(
                            move || HarrisLinkedList::from_iter(init_clone.d.iter()),
                            ops.clone(),
                            t,
                            init_data.d.len(),
                        );
                        res_harris_lock_free.print_summary();
                        sum_harris += res_harris_lock_free.throughput_ops_sec / 1_000_000.0;
                        bench_results.push(res_harris_lock_free);
                    }

                    if test_list.harris_seqcst {
                        let init_clone = init_data.clone();
                        let res_harris_lock_free_seqcst = run_benchmark(
                            move || HarrisLinkedListSeqCst::from_iter(init_clone.d.iter()),
                            ops.clone(),
                            t,
                            init_data.d.len(),
                        );
                        res_harris_lock_free_seqcst.print_summary();
                        sum_harris_seqcst +=
                            res_harris_lock_free_seqcst.throughput_ops_sec / 1_000_000.0;
                        bench_results.push(res_harris_lock_free_seqcst);
                    }
                }

                for (label, avg) in [
                    ("baseline", sum_baseline / runs as f64),
                    ("coarse", sum_coarse / runs as f64),
                    ("fine", sum_fine / runs as f64),
                    ("lazy list", sum_lazy_list / runs as f64),
                    ("lazy list SeqCst", sum_lazy_list_seqcst / runs as f64),
                    ("HarrisLinkedList", sum_harris / runs as f64),
                    ("HarrisLinkedList SeqCst", sum_harris_seqcst / runs as f64),
                ] {
                    if avg != 0.0 {
                        throughput_results
                            .entry(label)
                            .and_modify(|curr| curr.push(avg))
                            .or_insert_with(|| vec![avg]);
                    }
                }
            }

            let max_val = throughput_results
                .values()
                .flatten()
                .cloned()
                .reduce(f64::max)
                .unwrap_or(0.0)
                .max(1e-6)
                * 1.25;

            let caption = format!(
                "Strong Scaling (N={}, avg {} runs): Throughput vs. Threads ({:.0}% R / {:.0}% W)",
                dataset_len, runs, read_pct, write_pct
            );

            let png_path = plots_dir.join(format!(
                "throughput_scaling_len{}_w{:.0}.png",
                dataset_len, write_pct
            ));
            render_plot(
                BitMapBackend::new(&png_path, (960, 640)).into_drawing_area(),
                max_val,
                &caption,
                "Number of Threads",
                &thread_counts,
                &throughput_results,
            )?;
            println!("Successfully generated plot at {}!", png_path.display());

            let svg_path = plots_dir.join(format!(
                "throughput_scaling_len{}_w{:.0}.svg",
                dataset_len, write_pct
            ));
            render_plot(
                SVGBackend::new(&svg_path, (960, 640)).into_drawing_area(),
                max_val,
                &caption,
                "Number of Threads",
                &thread_counts,
                &throughput_results,
            )?;
            println!("Successfully generated plot at {}!", svg_path.display());

            all_throughputs.insert((dataset_len, ratio_idx), throughput_results);
        }
    }

    let max_t_idx = thread_counts.len() - 1;
    let max_t = thread_counts[max_t_idx];
    for (ratio_idx, &write_ratio) in write_ratios.iter().enumerate() {
        let read_pct = (1.0 - write_ratio) * 100.0;
        let write_pct = write_ratio * 100.0;
        let mut compare_results: BTreeMap<&str, Vec<f64>> = BTreeMap::new();

        for &dataset_len in &dataset_lens {
            if let Some(res_map) = all_throughputs.get(&(dataset_len, ratio_idx)) {
                for (&label, vals) in res_map {
                    compare_results
                        .entry(label)
                        .or_default()
                        .push(vals[max_t_idx]);
                }
            }
        }

        let max_val = compare_results
            .values()
            .flatten()
            .cloned()
            .reduce(f64::max)
            .unwrap_or(0.0)
            .max(1e-6)
            * 1.25;

        let caption = format!(
            "Throughput vs. Dataset Length (t={}, avg {} runs, {:.0}% R / {:.0}% W)",
            max_t, runs, read_pct, write_pct
        );

        let png_path = plots_dir.join(format!(
            "throughput_vs_len_t{}_w{:.0}.png",
            max_t, write_pct
        ));
        render_plot(
            BitMapBackend::new(&png_path, (960, 640)).into_drawing_area(),
            max_val,
            &caption,
            "Dataset Length",
            &dataset_lens,
            &compare_results,
        )?;
        println!("Successfully generated plot at {}!", png_path.display());

        let svg_path = plots_dir.join(format!(
            "throughput_vs_len_t{}_w{:.0}.svg",
            max_t, write_pct
        ));
        render_plot(
            SVGBackend::new(&svg_path, (960, 640)).into_drawing_area(),
            max_val,
            &caption,
            "Dataset Length",
            &dataset_lens,
            &compare_results,
        )?;
        println!("Successfully generated plot at {}!", svg_path.display());
    }

    let n = bench_results.len();
    let mut name = Vec::with_capacity(n);
    let mut threads = Vec::with_capacity(n);
    let mut initialize_time_ms = Vec::with_capacity(n);
    let mut fail_ops = Vec::with_capacity(n);
    let mut fail_rate = Vec::with_capacity(n);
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

    for r in &bench_results {
        name.push(r.name.clone());
        threads.push(r.threads as u64);
        initialize_time_ms.push(r.initialize_time as u64);
        fail_ops.push(r.fail_ops as u64);
        fail_rate.push(r.fail_ops as f64 / r.total_ops as f64);
        total_ops.push(r.total_ops as u64);
        op_write_rate.push(r.op_write_rate);
        elapsed_ms.push(r.elapsed.as_secs_f64() * 1000.0);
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
        Column::new("fail_rate".into(), fail_rate),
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

    let csv_name = bench_res_dir.join(format!("linked_list_test-{}.csv", time));
    println!("Save data to {}", csv_name.to_str().unwrap());
    let mut csv_file = std::io::BufWriter::new(fs::File::create(csv_name)?);
    CsvWriter::new(&mut csv_file).finish(&mut df)?;

    Ok(())
}
