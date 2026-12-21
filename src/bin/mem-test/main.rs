use std::{
    error::Error,
    fmt::Display,
    sync::{
        Arc, RwLock,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

use crossbeam_epoch::{self as epoch, Atomic};
use meowlist::llist::{
    ConcurrentLL, LLError,
    harris_lock_free_list::HarrisLinkedList,
    lazy_list::{self, LazyList},
};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn basic_test<T, R>()
where
    R: Error,
    T: ConcurrentLL<i32, R> + Default + 'static + Display,
{
    let l = Arc::new(T::default());

    let mut threads = Vec::new();
    let create: Arc<RwLock<usize>> = Arc::new(RwLock::new(0));

    for i in 0..8 {
        let l = l.clone();
        let cnt = create.clone();
        threads.push(thread::spawn(move || {
            {
                let mut l = cnt.write().unwrap();
                *l += 1;
            }
            thread::sleep(Duration::from_millis(100));

            loop {
                let l = cnt.read().unwrap();
                if *l >= 5 {
                    break;
                }
            }

            eprintln!("[{i}] start!");

            for _ in 0..10 {
                let cnt = COUNTER.fetch_add(1, Ordering::Relaxed);
                l.insert(cnt as _, i).unwrap();
            }
            println!("{i}: {:?}", l.delete(30 as _));
        }))
    }

    for t in threads.into_iter() {
        t.join().unwrap();
    }

    println!("{}: {:#}", l.name(), l);

    let mut threads = Vec::new();
    for i in 0..16 {
        let l = l.clone();
        threads.push(thread::spawn(move || {
            l.delete(i as _).unwrap();
        }))
    }

    for t in threads.into_iter() {
        t.join().unwrap();
    }

    println!("{}: {:#}", l.name(), l);
}

fn main() {
    // basic_test::<LazyList<i32>, lazy_list::Error>();
    basic_test::<HarrisLinkedList<i32>, LLError>();
}
