//! What this PC is using. The parsers are pure; [`Sampler`] reads Linux.

use std::{fs, process::Command};

use crate::protocol::Stats;

/// Keeps the last CPU counters: a percentage is the difference between two readings.
#[derive(Default)]
pub struct Sampler {
    cpu: Option<(u64, u64)>,
}

impl Sampler {
    /// `None` if this system cannot be read.
    pub fn sample(&mut self) -> Option<Stats> {
        let now = cpu_times(&fs::read_to_string("/proc/stat").ok()?)?;
        let cpu_percent = self.cpu.replace(now).and_then(|then| percent(then, now));
        let (memory_used_kb, memory_total_kb) = memory(&fs::read_to_string("/proc/meminfo").ok()?)?;
        // The standard library cannot ask for free space; df can, without one more dependency.
        let df = Command::new("df").args(["-kP", "/"]).output().ok()?;
        let (disk_used_kb, disk_total_kb) = disk(&String::from_utf8(df.stdout).ok()?)?;
        Some(Stats {
            cpu_percent,
            memory_used_kb,
            memory_total_kb,
            disk_used_kb,
            disk_total_kb,
        })
    }
}

/// (busy, total) ticks from the first line of `/proc/stat`.
fn cpu_times(stat: &str) -> Option<(u64, u64)> {
    let mut fields = stat.lines().next()?.split_whitespace();
    if fields.next()? != "cpu" {
        return None;
    }
    // user nice system idle iowait irq softirq steal; guest time is already inside user.
    let ticks: Vec<u64> = fields.take(8).map_while(|f| f.parse().ok()).collect();
    let total: u64 = ticks.iter().sum();
    let idle = ticks.get(3)? + ticks.get(4)?;
    Some((total - idle, total))
}

fn percent(then: (u64, u64), now: (u64, u64)) -> Option<u64> {
    let total = now.1.checked_sub(then.1).filter(|&t| t > 0)?;
    let busy = now.0.saturating_sub(then.0).min(total);
    Some((busy * 100 + total / 2) / total)
}

/// (used, total) in KiB. Used is what is not available to new programs.
fn memory(meminfo: &str) -> Option<(u64, u64)> {
    let value = |name: &str| -> Option<u64> {
        let line = meminfo.lines().find_map(|l| l.strip_prefix(name))?;
        line.split_whitespace().next()?.parse().ok()
    };
    let total = value("MemTotal:")?;
    Some((total.saturating_sub(value("MemAvailable:")?), total))
}

/// (used, total) in KiB from `df -kP` of one filesystem.
fn disk(df: &str) -> Option<(u64, u64)> {
    let mut fields = df.lines().nth(1)?.split_whitespace().skip(1);
    let total: u64 = fields.next()?.parse().ok()?;
    let used: u64 = fields.next()?.parse().ok()?;
    Some((used.min(total), total))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_is_the_busy_share_between_two_readings() {
        let then = cpu_times("cpu  100 0 100 700 100 0 0 0 5 0\ncpu0 1 2").unwrap();
        let now = cpu_times("cpu  150 0 150 750 150 0 0 0 5 0").unwrap();
        assert_eq!(then, (200, 1000));
        assert_eq!(percent(then, now), Some(50));
        assert_eq!(percent(now, now), None);
        assert_eq!(cpu_times("intr 1 2"), None);
    }

    #[test]
    fn memory_and_disk_come_as_used_and_total() {
        let meminfo = "MemTotal: 1000 kB\nMemFree: 10 kB\nMemAvailable: 400 kB\n";
        assert_eq!(memory(meminfo), Some((600, 1000)));
        assert_eq!(memory("MemTotal: 1000 kB\n"), None);
        let df =
            "Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/a 500 200 300 40% /\n";
        assert_eq!(disk(df), Some((200, 500)));
        assert_eq!(disk("header only\n"), None);
    }

    #[test]
    fn this_pc_can_be_read() {
        let mut sampler = Sampler::default();
        assert_eq!(sampler.sample().unwrap().cpu_percent, None);
    }
}
