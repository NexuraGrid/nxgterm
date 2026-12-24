//! Timing shared by the benchmarks: warm-up runs that do not count, then
//! the median and the spread of the measured ones.

use std::time::{Duration, Instant};

const WARM_UP: usize = 5;
const MIN_RUNS: usize = 20;
const MAX_RUNS: usize = 300;
/// How long each benchmark keeps measuring past [`MIN_RUNS`].
const BUDGET: Duration = Duration::from_millis(1500);

/// Prints the times of `run`, and its throughput when it handles `bytes`.
/// Skipped unless `name` contains the first argument that is not a flag.
pub fn measure(name: &str, bytes: Option<usize>, mut run: impl FnMut()) {
    let filter = std::env::args().skip(1).find(|arg| !arg.starts_with('-'));
    if filter.is_some_and(|filter| !name.contains(&filter)) {
        return;
    }
    for _ in 0..WARM_UP {
        run();
    }
    let started = Instant::now();
    let mut times = Vec::new();
    while times.len() < MIN_RUNS || (times.len() < MAX_RUNS && started.elapsed() < BUDGET) {
        let start = Instant::now();
        run();
        times.push(start.elapsed());
    }
    times.sort_unstable();
    let ms = |time: Duration| time.as_secs_f64() * 1000.0;
    let median = times[times.len() / 2];
    let p95 = times[times.len() * 95 / 100];
    let rate = bytes.map_or(String::new(), |bytes| {
        let mib = bytes as f64 / f64::from(1 << 20);
        format!("  {:7.1} MiB/s", mib / median.as_secs_f64())
    });
    println!(
        "{name:44} median {:8.3} ms  min {:8.3}  p95 {:8.3}  n={}{rate}",
        ms(median),
        ms(times[0]),
        ms(p95),
        times.len(),
    );
}
