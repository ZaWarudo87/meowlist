use std::{fs, path::PathBuf};

use polars::prelude::*;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let proot = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let bench_res_dir_name = proot.join("bench_res");

    // let bench_res_dir = fs::read_dir(&bench_res_dir_name)?;
    let dh = LazyFrame::scan_parquet(
        bench_res_dir_name
            .join("*.parquet")
            .to_str()
            .unwrap()
            .into(),
        ScanArgsParquet::default(),
    )?;

    let filter = dh
        .clone()
        .filter(col("name").eq(lit("Coarse-Grained-RWLock")))
        .select([
            col("name"),
            col("threads"),
            col("initialize_list_len"),
            col("elapsed_ms"),
            col("total_ops"),
            col("fail_ops"),
            col("op_write_rate"),
        ])
        .collect()?;

    println!("{}", filter);

    /* let dh: Vec<_> = bench_res_dir
    .filter_map(|e| {
        let Ok(entry) = e else { return None };
        let Ok(ft) = entry.file_type() else {
            return None;
        };
        if !ft.is_file() {
            return None;
        }

        let path = entry.path();
        let ext = path.extension()?.to_str()?;
        if ext != "parquet" {
            return None;
        }

        fs::File::open(path).ok()
    })
    .map(|f| ParquetReader::new(f).finish())
    .collect(); */

    Ok(())
}
