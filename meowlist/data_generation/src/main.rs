use std::{collections::BTreeSet, env, fs, io, sync::Arc, thread};

use data_generation::{
    Elem, InitData, LinkedListOp, ListDumpData, OpData, args_parser, dump_list_file, ops_file,
    store_data_serialized,
};
use index_list::IndexList;
use rand::distr::Bernoulli;
use rand_distr::Distribution;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = args_parser::parse_args(env::args())?;

    match fs::create_dir(&args.output_dir) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e),
        Ok(()) => Ok(()),
    }?;

    let init_data_location = args.output_dir.clone().join("init_data.bin");
    let mut init_data_f = std::fs::File::create(init_data_location)?;
    let mut init_data: InitData = InitData::default();

    for i in 0..args.init_size {
        init_data.d.push(Elem::new(i, rand::random()));
    }

    store_data_serialized(&mut init_data_f, &init_data)?;

    let mut thread_pool = Vec::new();

    let args_arc = Arc::new(args);
    let init_data_arc = Arc::new(init_data);

    for write_ratio in args_arc.write_ratios.iter() {
        let init_data = init_data_arc.clone();
        let args = args_arc.clone();
        let write_ratio = *write_ratio;

        let t = thread::spawn(
            move || -> Result<(f64, i32, i32, i32, i32, usize), io::Error> {
                let mut rng = rand::rng();
                let mut list: IndexList<Elem> = IndexList::from_iter(init_data.d.clone());

                let mut curr_existed_id = BTreeSet::from_iter(0..args.init_size);
                let mut curr_unique_id = args.init_size;

                let path_data = args.output_dir.clone().join(ops_file!(write_ratio));
                let path_final_status = args.output_dir.clone().join(dump_list_file!(write_ratio));

                let mut write_op_file = fs::File::create(&path_data)?;
                let mut write_state_file = fs::File::create(&path_final_status)?;

                let bernoulli_sampler = Bernoulli::new(write_ratio).unwrap();

                let mut read_counter = 0;
                let mut update_counter = 0;
                let mut insert_counter = 0;
                let mut delete_counter = 0;
                let mut prev_idx = (list.last_index(), list.len() - 1);

                let ops: Vec<LinkedListOp> = (0..args.op_num)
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
                                // update
                                0.0..0.8 => {
                                    update_counter += 1;

                                    let data = rand::random();
                                    list.get_mut(idx_list).unwrap().update_value(data);
                                    LinkedListOp::Modified { idx, data }
                                }
                                // insert
                                0.8..0.9 => {
                                    insert_counter += 1;

                                    let data = rand::random();
                                    let d = Elem::new(curr_unique_id, data);
                                    curr_existed_id.insert(curr_unique_id);
                                    curr_unique_id += 1;

                                    list.insert_after(idx_list, d);

                                    LinkedListOp::Insert { idx, data }
                                }
                                // delete
                                0.9..1.0 => {
                                    delete_counter += 1;

                                    let d = list.remove(idx_list).unwrap();
                                    curr_existed_id.remove(&d.get_id());
                                    prev_idx = (list.last_index(), list.len() - 1);

                                    LinkedListOp::Remove { idx }
                                }
                                _ => panic!("This shold not happened"),
                            }
                        } else {
                            let ans = *list.get(idx_list).unwrap();
                            read_counter += 1;
                            LinkedListOp::Lookup { idx, ans }
                        }
                    })
                    .collect();

                let list: Vec<Elem> = Vec::from_iter(list);
                let list_dump_data = ListDumpData { d: list };
                let ops_data = OpData { d: ops };

                store_data_serialized(&mut write_op_file, &ops_data)?;
                store_data_serialized(&mut write_state_file, &list_dump_data)?;

                use plotters::prelude::*;

                let minimum_sample_count = 10;
                let sample_range = std::cmp::max(500, args.op_num / minimum_sample_count) as usize;
                let sample_len = args.op_num as usize / sample_range
                    + if (args.op_num as usize).is_multiple_of(sample_range) {
                        0
                    } else {
                        1
                    };

                let graph_path = args
                    .output_dir
                    .clone()
                    .join(format!("graph_{}.svg", write_ratio));
                let root = SVGBackend::new(&graph_path, (1200, 800)).into_drawing_area();
                root.fill(&WHITE).unwrap();
                let root = root.margin(30, 30, 30, 30);

                let mut write_ops = vec![(0usize, 0usize); sample_len];
                let mut read_ops = vec![(0usize, 0usize); sample_len];
                let mut insert_ops = vec![(0usize, 0usize); sample_len];
                let mut delete_ops = vec![(0usize, 0usize); sample_len];
                let mut max_count = 0usize;

                for (cur_idx, ops) in ops_data.d.iter().enumerate() {
                    let (item, count) = match ops {
                        LinkedListOp::Lookup { idx: _, ans: _ } => {
                            read_ops.get_mut(cur_idx / sample_range).unwrap()
                        }
                        LinkedListOp::Modified { idx: _, data: _ } => {
                            write_ops.get_mut(cur_idx / sample_range).unwrap()
                        }
                        LinkedListOp::Insert { idx: _, data: _ } => {
                            insert_ops.get_mut(cur_idx / sample_range).unwrap()
                        }
                        LinkedListOp::Remove { idx: _ } => {
                            delete_ops.get_mut(cur_idx / sample_range).unwrap()
                        }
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
                    .build_cartesian_2d(0..args.op_num as usize, 0usize..max_count)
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
                        &|c, s, st| {
                            EmptyElement::at(c)    // We want to construct a composed element on-the-fly
            + Circle::new((0,0),s,st.filled()) // At this point, the new pixel coordinate is established
                            // + Text::new(format!("{:?}", c), (10, 0), ("sans-serif", 10).into_font());
                        },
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
                        &|c, s, st| {
                            EmptyElement::at(c)    // We want to construct a composed element on-the-fly
            + Circle::new((0,0),s,st.filled()) // At this point, the new pixel coordinate is established
                            // + Text::new(format!("{:?}", c), (10, 0), ("sans-serif", 10).into_font());
                        },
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
                        &|c, s, st| {
                            EmptyElement::at(c)    // We want to construct a composed element on-the-fly
            + Circle::new((0,0),s,st.filled()) // At this point, the new pixel coordinate is established
                            // + Text::new(format!("{:?}", c), (10, 0), ("sans-serif", 10).into_font());
                        },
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
                        &|c, s, st| {
                            EmptyElement::at(c)    // We want to construct a composed element on-the-fly
            + Circle::new((0,0),s,st.filled()) // At this point, the new pixel coordinate is established
                            // + Text::new(format!("{:?}", c), (10, 0), ("sans-serif", 10).into_font());
                        },
                    ))
                    .unwrap();
                chart
                    .draw_series(LineSeries::new(delete_ops, &RED))
                    .unwrap();

                root.present().unwrap();
                Ok((
                    write_ratio,
                    read_counter,
                    update_counter,
                    insert_counter,
                    delete_counter,
                    list_dump_data.d.len(),
                ))
            },
        );

        thread_pool.push(t);
    }

    for (cnt, t) in thread_pool.into_iter().enumerate() {
        let (write_ratio, rc, uc, ic, dc, dump_data_len) = t.join().unwrap().unwrap();
        if cnt == 0 {
            println!("==============");
        }
        println!("Ratio {write_ratio}");
        println!("\tRead count: {rc}");
        println!("\tUpdate count: {uc}");
        println!("\tInsert count: {ic}");
        println!("\tDelete count: {dc}");
        println!("\tfinal len: {dump_data_len}");
        println!("==============");
    }
    Ok(())
}
