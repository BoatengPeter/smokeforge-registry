//! Process metrics: CPU time, resident memory, and open file descriptors. They
//! are read from `/proc` at each export, so they exist on Linux only; elsewhere
//! nothing is recorded.

use std::fs;

use opentelemetry::{KeyValue, metrics::Meter};

/// Clock ticks per second in `/proc/self/stat`. The kernel fixes this unit
/// (`USER_HZ`) at 100 on every architecture this API is built for.
const TICKS_PER_SECOND: f64 = 100.0;

/// Registers the process metrics on `meter`.
pub(super) fn observe(meter: &Meter) {
    meter
        .f64_observable_counter("process.cpu.time")
        .with_unit("s")
        .with_description("Total CPU seconds broken down by different CPU modes.")
        .with_callback(|observer| {
            if let Some((user, system)) = read("/proc/self/stat").as_deref().and_then(cpu_seconds) {
                observer.observe(user, &[KeyValue::new("cpu.mode", "user")]);
                observer.observe(system, &[KeyValue::new("cpu.mode", "system")]);
            }
        })
        .build();
    meter
        .i64_observable_up_down_counter("process.memory.usage")
        .with_unit("By")
        .with_description("The amount of physical memory in use.")
        .with_callback(|observer| {
            if let Some(bytes) = read("/proc/self/status")
                .as_deref()
                .and_then(resident_bytes)
            {
                observer.observe(bytes, &[]);
            }
        })
        .build();
    meter
        .i64_observable_up_down_counter("process.unix.file_descriptor.count")
        .with_unit("{file_descriptor}")
        .with_description("Number of unix file descriptors in use by the process.")
        .with_callback(|observer| {
            if let Some(count) = open_descriptors() {
                observer.observe(count, &[]);
            }
        })
        .build();
}

fn read(path: &str) -> Option<String> {
    fs::read_to_string(path).ok()
}

/// User and system CPU seconds from `/proc/self/stat`.
fn cpu_seconds(stat: &str) -> Option<(f64, f64)> {
    // The command name, in parentheses, may itself hold spaces and
    // parentheses; the numbered fields start after the last one. utime and
    // stime are fields 14 and 15, and the first field here is number 3.
    let (_, fields) = stat.rsplit_once(") ")?;
    let mut ticks = fields
        .split_whitespace()
        .skip(11)
        .map(|field| field.parse::<f64>().ok());

    Some((
        ticks.next()?? / TICKS_PER_SECOND,
        ticks.next()?? / TICKS_PER_SECOND,
    ))
}

/// Resident memory from the `VmRSS:   1234 kB` line of `/proc/self/status`.
fn resident_bytes(status: &str) -> Option<i64> {
    let line = status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))?;
    let kibibytes: i64 = line.trim().strip_suffix("kB")?.trim().parse().ok()?;

    Some(kibibytes * 1024)
}

fn open_descriptors() -> Option<i64> {
    let count = fs::read_dir("/proc/self/fd").ok()?.count();

    // Listing the directory opens one descriptor of its own.
    i64::try_from(count).ok().map(|count| count - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_seconds_skips_a_command_name_with_parentheses() {
        let stat = "7 (my (odd) app) S 1 7 7 0 -1 4194304 900 0 0 0 250 50 0 0 20 0 9 0 100";

        assert_eq!(cpu_seconds(stat), Some((2.5, 0.5)));
    }

    #[test]
    fn resident_bytes_reads_the_rss_line() {
        let status = "Name:\tapp\nVmPeak:\t  9000 kB\nVmRSS:\t    2048 kB\nThreads:\t9\n";

        assert_eq!(resident_bytes(status), Some(2_097_152));
    }

    #[test]
    fn malformed_input_records_nothing() {
        assert_eq!(cpu_seconds("7 (app) S 1"), None);
        assert_eq!(resident_bytes("Name:\tapp\n"), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn this_process_has_memory_and_descriptors() {
        let status = read("/proc/self/status").expect("/proc/self/status");

        assert!(resident_bytes(&status).is_some_and(|bytes| bytes > 0));
        assert!(open_descriptors().is_some_and(|count| count > 0));
    }
}
