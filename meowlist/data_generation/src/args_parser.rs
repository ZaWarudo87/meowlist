use std::{env, path};

pub struct ArgsContent {
    pub init_size: u64,
    pub op_num: u64,
    pub output_dir: path::PathBuf,
    pub write_ratios: Vec<f64>,
}

pub fn parse_args(args: env::Args) -> Result<ArgsContent, String> {
    let args: Vec<String> = args.collect();
    let usage = format!(
        "usage: {} [init_size] [op_num] [distribution] [output_dir] [write_ratio...]",
        args[0]
    );

    if args.len() < 4 {
        return Err(format!("Too few arguments!\n{usage}"));
    }

    let init_size = match args[1].parse() {
        Err(e) => return Err(format!("{e}")),
        Ok(s) => s,
    };

    let op_num = match args[2].parse() {
        Err(e) => {
            return Err(format!("{e}"));
        }
        Ok(n) => n,
    };

    let output_dir = path::PathBuf::from(&args[3]);

    let mut write_ratio = Vec::new();
    for i in 4..args.len() {
        let f: f64 = match args[i].parse() {
            Err(e) => return Err(format!("{e}")),
            Ok(f) if f > 1.0 => return Err(format!("{f} is greater than 1")),
            Ok(f) if f < 0.0 => return Err(format!("{f} is smaller than 0")),
            Ok(f) => f,
        };
        write_ratio.push(f);
    }

    Ok(ArgsContent {
        init_size,
        op_num,
        output_dir,
        write_ratios: write_ratio,
    })
}
