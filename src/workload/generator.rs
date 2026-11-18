use index_list::IndexList;
use plotters::prelude::*;
use rand::distr::{Bernoulli, Distribution};
use std::{collections::BTreeSet, fs, io, path::PathBuf, sync::Arc, thread};

use super::dumper::{ListDumpData, store_data_serialized};
use super::{Elem, InitData, Op, OpData};
use crate::{dump_list_file, ops_file};

#[derive(Debug, Clone)]
pub struct GeneratorConfig {
    pub output_dir: PathBuf,
    pub init_size: u64,
    pub op_num: u64,
    pub write_ratios: Vec<f64>,
    pub generate_plots: bool,
}

#[derive(Debug, Clone)]
pub struct RatioStats {
    pub write_ratio: f64,
    pub read_count: i32,
    pub update_count: i32,
    pub insert_count: i32,
    pub delete_count: i32,
    pub final_len: usize,
}

pub fn generate_test_data(
    config: &GeneratorConfig,
) -> Result<Vec<RatioStats>, Box<dyn std::error::Error>> {
    match fs::create_dir_all(&config.output_dir) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e),
        Ok(()) => Ok(()),
    }?;

    let init_data_location = config.output_dir.join("init_data.bin");
    let mut init_data_f = fs::File::create(init_data_location)?;
    let mut init_data = InitData::default();

    for i in 0..config.init_size {
        init_data.d.push(Elem::new(i, rand::random()));
    }

    store_data_serialized(&mut init_data_f, &init_data)?;

    let mut thread_pool = Vec::new();
    let config_arc = Arc::new(config.clone());
    let init_data_arc = Arc::new(init_data);

    for &write_ratio in config_arc.write_ratios.iter() {
        let init_data = init_data_arc.clone();
        let cfg = config_arc.clone();

        let t = thread::spawn(move || -> Result<RatioStats, io::Error> {
            let mut rng = rand::rng();
            let mut list: IndexList<Elem> = IndexList::from_iter(init_data.d.clone());

            let mut curr_existed_id = BTreeSet::from_iter(0..cfg.init_size);
            let mut curr_unique_id = cfg.init_size;

            let path_data = cfg.output_dir.join(ops_file!(write_ratio));
            let path_final_status = cfg.output_dir.join(dump_list_file!(write_ratio));

            let mut write_op_file = fs::File::create(&path_data)?;
            let mut write_state_file = fs::File::create(&path_final_status)?;

            let bernoulli_sampler = Bernoulli::new(write_ratio).unwrap();

            let mut read_counter = 0;
            let mut update_counter = 0;
            let mut insert_counter = 0;
            let mut delete_counter = 0;
            let mut prev_idx = (list.last_index(), list.len() - 1);

            let ops: Vec<Op> = (0..cfg.op_num)
                .map(|_| {
                    let idx = rand::random_range(0..list.len());
                    let mut idx_list;

                    if idx.abs_diff(prev_idx.1) < idx {
                        idx_list = prev_idx.0;

                        if prev_idx.1 > idx {
                            for _i in 0..idx.abs_diff(prev_idx.1) {
                                idx_list = list.prev_index(idx_list);
                            }
                        } else if prev_idx.1 < idx {
                            for _i in 0..idx.abs_diff(prev_idx.1) {
                                idx_list = list.next_index(idx_list);
                            }
                        }
                    } else {
                        idx_list = list.first_index();
                        for _i in 0..idx {
                            idx_list = list.next_index(idx_list);
                        }
                    }
                    prev_idx = (idx_list, idx);

                    if bernoulli_sampler.sample(&mut rng) {
                        let prop = rand::random_range(0.0..1.0);

                        match prop {
                            0.0..0.8 => {
                                update_counter += 1;

                                let data = rand::random();
                                list.get_mut(idx_list).unwrap().update_value(data);
                                Op::Update(idx as u64, data as u64)
                            }
                            0.8..0.9 => {
                                insert_counter += 1;

                                let data = rand::random();
                                let d = Elem::new(curr_unique_id, data);
                                curr_existed_id.insert(curr_unique_id);
                                curr_unique_id += 1;

                                list.insert_after(idx_list, d);

                                Op::Insert(idx as u64, data as u64)
                            }
                            0.9..1.0 => {
                                delete_counter += 1;

                                let d = list.remove(idx_list).unwrap();
                                curr_existed_id.remove(&d.get_id());
                                prev_idx = (list.last_index(), list.len() - 1);

                                Op::Delete(idx as u64)
                            }
                            _ => panic!("This should not happen"),
                        }
                    } else {
                        let _ = *list.get(idx_list).unwrap();
                        read_counter += 1;
                        Op::Search(idx as u64)
                    }
                })
                .collect();

            let list: Vec<Elem> = Vec::from_iter(list);
            let list_dump_data = ListDumpData { d: list };
            let ops_data = OpData { d: ops };

            store_data_serialized(&mut write_op_file, &ops_data)?;
            store_data_serialized(&mut write_state_file, &list_dump_data)?;

            if cfg.generate_plots {
                let minimum_sample_count = 10;
                let sample_range =
                    std::cmp::max(500, cfg.op_num / minimum_sample_count) as usize;
                let sample_len = cfg.op_num as usize / sample_range
                    + if (cfg.op_num as usize).is_multiple_of(sample_range) {
                        0
                    } else {
                        1
                    };

                let graph_path = cfg.output_dir.join(format!("graph_{}.svg", write_ratio));
                let root = SVGBackend::new(&graph_path, (1200, 800)).into_drawing_area();
                root.fill(&WHITE).unwrap();
                let root = root.margin(30, 30, 30, 30);

                let mut write_ops = vec![(0usize, 0usize); sample_len];
                let mut read_ops = vec![(0usize, 0usize); sample_len];
                let mut insert_ops = vec![(0usize, 0usize); sample_len];
                let mut delete_ops = vec![(0usize, 0usize); sample_len];
                let mut max_count = 0usize;

                for (cur_idx, op) in ops_data.d.iter().enumerate() {
                    let (item, count) = match op {
                        Op::Search(_) => read_ops.get_mut(cur_idx / sample_range).unwrap(),
                        Op::Update(_, _) => write_ops.get_mut(cur_idx / sample_range).unwrap(),
                        Op::Insert(_, _) => insert_ops.get_mut(cur_idx / sample_range).unwrap(),
                        Op::Delete(_) => delete_ops.get_mut(cur_idx / sample_range).unwrap(),
                    };
                    *item = (cur_idx / sample_range) * sample_range;
                    *count += 1;
                    max_count = std::cmp::max(max_count, *count);
                }
                let point_size = 4;
                max_count = (max_count as f64 * 1.1) as usize;

                let mut chart = ChartBuilder::on(&root)
                    .x_label_area_size(40)
                    .y_label_area_size(40)
                    .build_cartesian_2d(0..cfg.op_num as usize, 0usize..max_count)
                    .unwrap();

                chart
                    .configure_mesh()
                    .x_labels(5)
                    .y_labels(5)
                    .draw()
                    .unwrap();

                chart
                    .draw_series(PointSeries::of_element(
                        read_ops.clone(),
                        point_size,
                        &BLACK,
                        &|c, s, st| EmptyElement::at(c) + Circle::new((0, 0), s, st.filled()),
                    ))
                    .unwrap();
                chart
                    .draw_series(LineSeries::new(read_ops, &BLACK))
                    .unwrap();

                chart
                    .draw_series(PointSeries::of_element(
                        write_ops.clone(),
                        point_size,
                        &BLUE,
                        &|c, s, st| EmptyElement::at(c) + Circle::new((0, 0), s, st.filled()),
                    ))
                    .unwrap();
                chart
                    .draw_series(LineSeries::new(write_ops, &BLUE))
                    .unwrap();

                chart
                    .draw_series(PointSeries::of_element(
                        insert_ops.clone(),
                        point_size,
                        &GREEN,
                        &|c, s, st| EmptyElement::at(c) + Circle::new((0, 0), s, st.filled()),
                    ))
                    .unwrap();
                chart
                    .draw_series(LineSeries::new(insert_ops, &GREEN))
                    .unwrap();

                chart
                    .draw_series(PointSeries::of_element(
                        delete_ops.clone(),
                        point_size,
                        &RED,
                        &|c, s, st| EmptyElement::at(c) + Circle::new((0, 0), s, st.filled()),
                    ))
                    .unwrap();
                chart
                    .draw_series(LineSeries::new(delete_ops, &RED))
                    .unwrap();

                root.present().unwrap();
            }

            Ok(RatioStats {
                write_ratio,
                read_count: read_counter,
                update_count: update_counter,
                insert_count: insert_counter,
                delete_count: delete_counter,
                final_len: list_dump_data.d.len(),
            })
        });

        thread_pool.push(t);
    }

    let mut results = Vec::with_capacity(thread_pool.len());
    for t in thread_pool {
        results.push(t.join().unwrap()?);
    }

    Ok(results)
}
