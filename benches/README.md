# Benchmarks

```sh
cargo bench -p nxg-core      # parsing throughput, history search
cargo bench -p nxg-render    # painting a frame on the CPU
# A frame on the GPU, offscreen:
cargo test --release -p nxg-render gpu_frame_times -- --ignored --nocapture
```

Add `-- <part of a name>` to `cargo bench` to run only some. Each one
discards 5 warm-up runs and prints the median, minimum and 95th percentile.
To compare a change, keep the old executable from `target/release/deps` and
run old and new in turns: numbers from another moment or machine do not
compare.

## Results of 2026-12-23

Intel i5-1035G1 with its UHD Graphics, Linux, a desktop in use. Medians;
each range covers all the runs made.

| What | Before | After |
|---|---|---|
| Parse log lines, 200x60 | 4.6-4.7 MiB/s | 17-22 MiB/s |
| Parse wide and combining chars | 3.7-4.2 MiB/s | 19-23 MiB/s |
| CPU frame, 1080p, all text new | 13-14 ms | 10-11 ms |
| CPU frame, 1080p, one letter typed | the same, 13-14 ms | 0.4 ms |
| CPU frame, 4K, all text new | 52-94 ms | 42-44 ms |
| CPU frame, 4K, one letter typed | the same, 52-94 ms | 1.0 ms |

- **Parsing** copied the whole grid for every line. It is a ring of rows
  now.
- **The CPU renderer** repaints only the rows that changed. The times do not
  include sending the frame to the system, which is still done whole.
- **The GPU renderer** was left as it was: a full frame takes 4.3 ms at
  1080p and 14 ms at 4K, most of it building the quads.
- **Search** takes 14 ms with 10,000 lines of history and 142 ms with
  100,000, for every key. Not changed.
