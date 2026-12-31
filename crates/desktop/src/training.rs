//! Opening the trainer, a program of its own next to the app's.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, bail};
use cs2_drills::Setup;
use gpui_kit::Context;

use crate::state::{Event, Failed, State, background};

impl State {
    /// Open the trainer with `setup`, unless it is open already. A run it
    /// saves shows by itself: the app watches the database.
    pub fn train(&mut self, setup: Setup, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.training, true) {
            return;
        }
        cx.notify();
        let run = background(cx, move || run(&trainer()?, &cs2_cli::local::data_dir()?.join("trainer.log"), &setup));
        cx.spawn(async move |state, cx| {
            let ended = run.await;
            let _ = state.update(cx, |state, cx| {
                state.training = false;
                if let Err(Failed(why)) = ended {
                    cx.emit(Event::Toast(why));
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// The trainer's program: installed next to the app's.
pub fn trainer() -> Result<PathBuf> {
    let app = std::env::current_exe().context("finding the app's folder")?;
    Ok(app.with_file_name(format!("prem-track-trainer{}", std::env::consts::EXE_SUFFIX)))
}

/// Run the trainer until it is closed. What it prints goes to `log`: started
/// from a launcher, nobody would see it.
fn run(program: &Path, log: &Path, setup: &Setup) -> Result<()> {
    if !program.is_file() {
        bail!("The trainer isn't installed: there is no {}", program.display());
    }
    let printed = File::create(log).with_context(|| format!("creating {}", log.display()))?;
    let status = Command::new(program)
        .arg(serde_json::to_string(setup)?)
        .stdin(std::process::Stdio::null())
        .stdout(printed.try_clone()?)
        .stderr(printed)
        .status()
        .with_context(|| format!("starting {}", program.display()))?;
    if !status.success() {
        bail!("The trainer stopped by itself. It needs a graphics driver with Vulkan, Direct3D 12 or OpenGL; why it stopped is in {}", log.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    // GPUI has a `test` of its own.
    use core::prelude::v1::test;

    #[test]
    fn a_missing_trainer_is_said_so() {
        let e = run(Path::new("/nowhere/prem-track-trainer"), Path::new("/nowhere/log"), &Setup::default()).unwrap_err();
        assert!(e.to_string().starts_with("The trainer isn't installed"), "{e}");
    }

    #[cfg(unix)]
    #[test]
    fn a_trainer_that_fails_points_to_what_it_printed() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = std::env::temp_dir().join(format!("prem-track-training-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (program, log) = (dir.join("trainer"), dir.join("log"));
        std::fs::write(&program, "#!/bin/sh\necho \"$1\"\necho broken >&2\nexit 1\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let e = run(&program, &log, &Setup::default()).unwrap_err();
        assert!(e.to_string().contains(log.to_str().unwrap()), "{e}");
        let printed = std::fs::read_to_string(&log).unwrap();
        let (setup, why) = printed.trim_end().split_once('\n').unwrap();
        assert_eq!(serde_json::from_str::<Setup>(setup).unwrap(), Setup::default());
        assert_eq!(why, "broken");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
