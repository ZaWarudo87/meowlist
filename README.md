# meowlist
A Multi-threaded Execution On Write-heavy concurrent linked list implemented with Rust.

# Code Structure

Please implement parallel linked lists under `src/llist` and inherit `ConcurrentLL`. After that, please add `pub mod [impl_llist]` in `src/llist/mod.rs`.

You can run benchmark by calling it in `main.rs` like `StdLL` (baseline).

```sh
src
├── bench                   # benchmark function
│   └── mod.rs              # main benchmark
├── bin                     # report material / data generator
│   └── data_gen
│       ├── args_parser.rs
│       ├── dumper.rs
│       └── main.rs
├── lib.rs                  # class / function exporter
├── llist                   # linked list implementations
│   ├── baseline.rs         # std linked list wrapper
│   └── mod.rs              # linked list interface
├── main.rs                 # draw thread speedup figure
└── workload                # test data gen function
    ├── mod.rs              # interface define
    └── synth.rs            # random gen 10% read 90% write data
```
