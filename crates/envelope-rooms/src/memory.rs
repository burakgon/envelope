//! How full the memory of this server is. A mailbox takes from one megabyte
//! when nobody looks at it to four in a busy hour, so a number of them alone is
//! too low or too high. When there is nothing left, the system first drops the
//! program itself and reads it from the disk again, over and over, until
//! nothing works any more, and then ends it: room has to be made before that.

use std::path::Path;
use std::sync::OnceLock;

/// Shares of what there is, in percent. From the first on, mailboxes give back
/// what they do not need right now, and none opens by itself…
pub(crate) const TIGHT: u64 = 70;
/// …from this one on, those that nobody looks at close…
pub(crate) const SHORT: u64 = 75;
/// …and from here on nobody comes in any more who is not there, until it is
/// less than [`SHORT`] again. The rest is needed: the program itself is in it,
/// and what the system keeps of the databases.
pub(crate) const FULL: u64 = 85;

/// The least that a mailbox takes.
const EACH: u64 = 1200 * 1024;
/// Memory maps of a mailbox. A process may have only so many of them, and then
/// opening a file fails.
const MAPS: u64 = 32;

/// In bytes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Memory {
    pub used: u64,
    pub most: u64,
}

impl Memory {
    /// Of this process; none when the system does not tell.
    pub fn now() -> Option<Memory> {
        static MOST: OnceLock<Option<u64>> = OnceLock::new();
        Some(Memory {
            used: used(&std::fs::read_to_string("/proc/self/status").ok()?)?,
            most: (*MOST.get_or_init(most))?,
        })
    }

    pub fn share(self) -> u64 {
        self.used.saturating_mul(100) / self.most.max(1)
    }

    /// How many of `open` mailboxes have to go until it is no more than
    /// [`TIGHT`].
    pub fn too_many(self, open: usize) -> usize {
        let over = self.used.saturating_sub(self.most / 100 * TIGHT);
        let each = (self.used / open.max(1) as u64).max(1);
        over.div_ceil(each) as usize
    }
}

/// How many mailboxes this server has room for at the most, should they be
/// opened faster than their memory is noticed.
pub(crate) fn mailboxes() -> usize {
    static MOST: OnceLock<usize> = OnceLock::new();
    *MOST.get_or_init(|| {
        let maps = std::fs::read_to_string("/proc/sys/vm/max_map_count").ok();
        let maps = maps.and_then(|n| n.trim().parse::<u64>().ok());
        let by_maps = maps.map(|n| n / MAPS);
        let by_memory = most().map(|most| most / EACH);
        let most = by_maps.into_iter().chain(by_memory).min();
        most.map_or(usize::MAX, |n| (n as usize).max(1))
    })
}

/// The memory that is this process's own, what was moved out to the disk
/// included, from `/proc/self/status`.
fn used(status: &str) -> Option<u64> {
    let anonymous = kilobytes(status, "RssAnon:")?;
    Some(anonymous + kilobytes(status, "VmSwap:").unwrap_or(0))
}

fn kilobytes(text: &str, name: &str) -> Option<u64> {
    let line = text.lines().find_map(|line| line.strip_prefix(name))?;
    let number = line.trim().strip_suffix("kB")?.trim();
    Some(number.parse::<u64>().ok()? * 1024)
}

/// What it may have: as much as the machine has, or the service it runs in.
fn most() -> Option<u64> {
    let machine = std::fs::read_to_string("/proc/meminfo").ok();
    let machine = machine.and_then(|text| kilobytes(&text, "MemTotal:"));
    let group = std::fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
    let group = of_group(Path::new("/sys/fs/cgroup"), &group);
    machine.into_iter().chain(group).min()
}

/// The least that the group this process is in, or one around it, may have.
fn of_group(root: &Path, group: &str) -> Option<u64> {
    let own = group.lines().find_map(|line| line.strip_prefix("0::/"))?;
    let own = root.join(own);
    let around = own.ancestors().take_while(|dir| dir.starts_with(root));
    around
        .flat_map(|dir| [dir.join("memory.high"), dir.join("memory.max")])
        // "max" when there is no limit.
        .filter_map(|file| std::fs::read_to_string(file).ok()?.trim().parse().ok())
        .min()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_system_tells() {
        let now = Memory::now().unwrap();
        assert!(now.used > 1024 * 1024, "{now:?}");
        assert!(now.used < now.most, "{now:?}");
        assert!(mailboxes() > 100);
    }

    #[test]
    fn the_smallest_limit_around_counts() {
        let root = tempfile::tempdir().unwrap();
        let own = root.path().join("system.slice/envelope.service");
        std::fs::create_dir_all(&own).unwrap();
        let of = || of_group(root.path(), "0::/system.slice/envelope.service\n");
        assert_eq!(of(), None);
        let write = |file: &str, text: &str| std::fs::write(root.path().join(file), text).unwrap();
        write("system.slice/envelope.service/memory.high", "max\n");
        write("system.slice/envelope.service/memory.max", "3500\n");
        assert_eq!(of(), Some(3500));
        write("system.slice/envelope.service/memory.high", "3000\n");
        assert_eq!(of(), Some(3000));
        write("system.slice/memory.max", "2000\n");
        assert_eq!(of(), Some(2000));
        assert_eq!(of_group(root.path(), "12:cpu:/x\n"), None);
    }

    #[test]
    fn as_many_go_as_it_takes() {
        let memory = |used| Memory { used, most: 1000 };
        assert_eq!(memory(850).share(), 85);
        // Each of a hundred has 8: thirteen are 104.
        assert_eq!(memory(800).too_many(100), 13);
        assert_eq!(memory(700).too_many(100), 0);
        assert_eq!(memory(900).too_many(0), 1);
        let text = "VmRSS:\t  900 kB\nRssAnon:\t     500 kB\nVmSwap:\t       4 kB\n";
        assert_eq!(used(text), Some(504 * 1024));
    }
}
