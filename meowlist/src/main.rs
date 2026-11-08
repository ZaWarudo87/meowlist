use std::error::Error;

use data_generation::{TestData, load_data};

fn main() -> Result<(), Box<dyn Error>> {
    let test_data: TestData = load_data("./data_generation/data/", vec![0.3, 0.5])?;
    Ok(())
}
