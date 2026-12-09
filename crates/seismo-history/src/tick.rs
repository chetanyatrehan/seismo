//! What the app hands the store every second, and which apps are worth keeping.

use crate::codec::{AppInfo, Totals};
use crate::time::Millis;

/// One app in a sample, with its names.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppSample {
    pub info: AppInfo,
    /// CPU use, 0 to 100, as a share of all logical CPUs.
    pub cpu: f32,
    /// Private memory in bytes.
    pub memory: u64,
    /// GPU use, 0 to 100.
    pub gpu: f32,
    pub processes: u16,
}

/// One sample, as the app takes it every second.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tick {
    pub time: Millis,
    pub totals: Totals,
    /// The busiest apps; see [`busiest`].
    pub apps: Vec<AppSample>,
}

/// How many apps are kept for each resource.
pub const TOP_CPU: usize = 8;
pub const TOP_MEMORY: usize = 8;
pub const TOP_GPU: usize = 4;

/// The positions in `items` of the apps worth keeping: the 8 using the most CPU, the 8
/// using the most memory and the 4 using the most GPU, each without duplicates. Apps
/// that use no CPU or GPU are not picked for those. Ties keep the order of `items`, so
/// the result is the same every time for the same input.
pub fn busiest<T>(
    items: &[T],
    cpu: impl Fn(&T) -> f32,
    memory: impl Fn(&T) -> u64,
    gpu: impl Fn(&T) -> f32,
) -> Vec<usize> {
    let mut picked: Vec<usize> = Vec::with_capacity(TOP_CPU + TOP_MEMORY + TOP_GPU);
    let mut add = |order: Vec<usize>, n: usize| {
        for i in order.into_iter().take(n) {
            if !picked.contains(&i) {
                picked.push(i);
            }
        }
    };

    let mut by_cpu: Vec<usize> = (0..items.len()).filter(|&i| cpu(&items[i]) > 0.0).collect();
    by_cpu.sort_by(|&a, &b| cpu(&items[b]).total_cmp(&cpu(&items[a])));
    add(by_cpu, TOP_CPU);

    let mut by_memory: Vec<usize> = (0..items.len()).collect();
    by_memory.sort_by(|&a, &b| memory(&items[b]).cmp(&memory(&items[a])));
    add(by_memory, TOP_MEMORY);

    let mut by_gpu: Vec<usize> = (0..items.len()).filter(|&i| gpu(&items[i]) > 0.0).collect();
    by_gpu.sort_by(|&a, &b| gpu(&items[b]).total_cmp(&gpu(&items[a])));
    add(by_gpu, TOP_GPU);

    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_top_of_each_resource_once() {
        // (cpu, memory, gpu)
        let mut apps: Vec<(f32, u64, f32)> = (0..30).map(|i| (0.0, i as u64, 0.0)).collect();
        apps[3] = (50.0, 1, 10.0); // busiest CPU and GPU, little memory
        apps[4] = (10.0, 1000, 0.0); // CPU and the most memory
        let picked = busiest(&apps, |a| a.0, |a| a.1, |a| a.2);
        assert_eq!(picked[0], 3);
        assert_eq!(picked[1], 4);
        // 2 CPU apps, then 8 memory apps (4 is already in), then no new GPU app.
        assert_eq!(picked.len(), 2 + 7);
        assert!(picked.contains(&29));
        let mut unique = picked.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), picked.len());
    }

    #[test]
    fn never_more_than_twenty() {
        let apps: Vec<(f32, u64, f32)> = (0..200)
            .map(|i| (i as f32, 1_000 - i as u64, (i % 7) as f32))
            .collect();
        let picked = busiest(&apps, |a| a.0, |a| a.1, |a| a.2);
        assert!(picked.len() <= TOP_CPU + TOP_MEMORY + TOP_GPU);
        // 8 by CPU (192 to 199), 8 by memory (0 to 7), and 3 new by GPU: app 6 is one of
        // the 4 busiest GPU apps but was already picked for memory.
        assert_eq!(picked.len(), 19);
    }

    #[test]
    fn empty_input() {
        let apps: Vec<(f32, u64, f32)> = Vec::new();
        assert!(busiest(&apps, |a| a.0, |a| a.1, |a| a.2).is_empty());
    }
}
