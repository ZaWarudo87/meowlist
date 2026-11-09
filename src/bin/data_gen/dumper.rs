use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Read, Write},
    path::{self, Path},
};

use meowlist::workload::{Elem, InitData, OpData};

#[macro_export]
macro_rules! ops_file {
    ($ratio: expr) => {
        format!("ops_{}.bin", $ratio)
    };
}

#[macro_export]
macro_rules! dump_list_file {
    ($ratio: expr) => {
        format!("list_dump_{}.bin", $ratio)
    };
}

pub struct TestData {
    pub init_data: InitData,
    pub ops: Vec<OpData>,
    pub ans: Vec<ListDumpData>,
}

#[derive(Debug, Serialize, Deserialize, Default, Clone, PartialEq, Eq)]
pub struct ListDumpData {
    pub d: Vec<Elem>,
}

pub fn store_data_serialized(f: &mut dyn Write, data: impl Serialize) -> Result<(), io::Error> {
    let bin_data = bincode::serialize(&data).unwrap();
    f.write_all(&bin_data)
}

pub fn load_data<P: AsRef<Path>, R: AsRef<[f64]>>(dir: P, ratio: R) -> Result<TestData, io::Error> {
    let dir = dir.as_ref();

    let init_data_path = path::PathBuf::from(dir).join("init_data.bin");
    let mut init_data_file = fs::File::open(&init_data_path)?;
    let init_data: InitData = load_data_from(&mut init_data_file)?;

    let mut ops_data = Vec::new();
    let mut dump_data = Vec::new();

    for r in ratio.as_ref().iter() {
        let dump_data_path = std::path::PathBuf::from(dir).join(dump_list_file!(r));
        let mut dump_data_file = fs::File::open(&dump_data_path)?;
        let dump: ListDumpData = load_data_from(&mut dump_data_file)?;

        let ops_data_path = path::PathBuf::from(dir).join(ops_file!(r));
        let mut ops_data_file = fs::File::open(ops_data_path)?;
        let ops: OpData = load_data_from(&mut ops_data_file)?;

        ops_data.push(ops);
        dump_data.push(dump);
    }

    Ok(TestData {
        init_data,
        ops: ops_data,
        ans: dump_data,
    })
}

pub fn load_data_from<T: serde::de::DeserializeOwned>(f: &mut dyn Read) -> Result<T, io::Error> {
    let mut buf = Vec::new();
    f.read_to_end(&mut buf)?;
    let data: T = bincode::deserialize(&buf).unwrap();
    Ok(data)
}
