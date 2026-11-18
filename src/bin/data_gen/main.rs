use std::env;

pub mod args_parser;
use crate::args_parser::parse_args;
use meowlist::workload::generator::{GeneratorConfig, generate_test_data};

pub fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = parse_args(env::args())?;

    let config = GeneratorConfig {
        output_dir: args.output_dir,
        init_size: args.init_size,
        op_num: args.op_num,
        write_ratios: args.write_ratios,
        generate_plots: true,
    };

    let stats = generate_test_data(&config)?;

    for (cnt, s) in stats.iter().enumerate() {
        if cnt == 0 {
            println!("==============");
        }
        println!("Ratio {}", s.write_ratio);
        println!("\tRead count: {}", s.read_count);
        println!("\tUpdate count: {}", s.update_count);
        println!("\tInsert count: {}", s.insert_count);
        println!("\tDelete count: {}", s.delete_count);
        println!("\tfinal len: {}", s.final_len);
        println!("==============");
    }

    Ok(())
}
