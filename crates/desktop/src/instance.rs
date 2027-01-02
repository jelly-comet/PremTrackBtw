//! The app runs once per user: two copies would sync the same matches and
//! overwrite each other's settings. The first holds a lock for as long as it
//! runs; starting the app again asks that one to show its window.

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};

pub struct Instance {
    /// Let go of when the app ends, however it does.
    _lock: File,
    /// Made by a later start: show the window.
    ask: PathBuf,
}

impl Instance {
    /// Be the running app, with the files for it in `dir`. `None` if another
    /// one is, which has been asked to show itself then.
    pub fn take(dir: &Path) -> std::io::Result<Option<Instance>> {
        std::fs::create_dir_all(dir)?;
        let ask = dir.join("app.show");
        let lock = File::options().create(true).truncate(false).write(true).open(dir.join("app.lock"))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                File::create(ask)?;
                return Ok(None);
            }
            Err(TryLockError::Error(e)) => return Err(e),
        }
        let instance = Instance { _lock: lock, ask };
        // Left by a start as an earlier run ended.
        instance.asked();
        Ok(Some(instance))
    }

    /// Whether the app was started again since the last call.
    pub fn asked(&self) -> bool {
        std::fs::remove_file(&self.ask).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_start_asks_the_first_to_show_itself() -> std::io::Result<()> {
        let dir = std::env::temp_dir().join(format!("prem-track-instance-{}", std::process::id()));
        let first = Instance::take(&dir)?.expect("nothing else runs");
        assert!(!first.asked());
        assert!(Instance::take(&dir)?.is_none());
        assert!(first.asked());
        assert!(!first.asked(), "once per start");
        drop(first);
        // A program another test starts just then holds a copy of the lock until it runs.
        let free = || (0..100).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(10));
            matches!(Instance::take(&dir), Ok(Some(_)))
        });
        assert!(free());
        std::fs::remove_dir_all(dir)
    }
}
