//! The Windows file-open dialog for importing a profile. Shown from a
//! thread of its own so the game keeps rendering while it is open; the
//! chosen file is handed to the main loop as a `profile import` command.

use std::path::PathBuf;
use std::sync::Mutex;
use std::thread::{Builder, JoinHandle};

use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};

use crate::{console, log};

struct DialogWorker {
    thread: Option<JoinHandle<()>>,
    stopping: bool,
}

impl DialogWorker {
    const fn new() -> Self {
        Self {
            thread: None,
            stopping: false,
        }
    }

    fn idle(&mut self) -> bool {
        if self.thread.as_ref().is_some_and(JoinHandle::is_finished) {
            let _ = self.thread.take().unwrap().join();
        }
        self.thread.is_none()
    }

    fn start(&mut self, run: impl FnOnce() + Send + 'static) -> std::io::Result<()> {
        if !self.stopping && self.idle() {
            self.thread = Some(
                Builder::new()
                    .name("profile-file-dialog".into())
                    .spawn(run)?,
            );
        }
        Ok(())
    }

    #[cfg(any(feature = "entrypoint", test))]
    fn stop(&mut self) -> bool {
        self.stopping = true;
        self.idle()
    }
}

static WORKER: Mutex<DialogWorker> = Mutex::new(DialogWorker::new());

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Opens the dialog in `folder` (the profile folder) unless one is open.
pub(super) fn open_profile(folder: Option<PathBuf>) {
    let spawned = WORKER
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .start(move || {
            if let Some(path) = pick(folder) {
                console::submit(&format!("profile import \"{}\"", path.display()));
            }
        });
    if let Err(e) = spawned {
        log!("ファイル選択を開けません: {e}");
    }
}

/// An open Win32 dialog may return through this DLL's code at any time.
#[cfg(feature = "entrypoint")]
pub(crate) fn stop() -> bool {
    WORKER.lock().unwrap_or_else(|e| e.into_inner()).stop()
}

/// Shows the dialog and returns the chosen file, if any.
fn pick(folder: Option<PathBuf>) -> Option<PathBuf> {
    // Pairs of display name and pattern, ending with an empty pair.
    let filter: Vec<u16> = "プロファイル (*.toml)\0*.toml\0すべてのファイル (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let title = wide("プロファイルを読み込む");
    // The profile folder may not exist yet (nothing saved).
    let initial = folder
        .filter(|f| f.is_dir())
        .map(|f| wide(&f.to_string_lossy()));
    let mut file = vec![0u16; 1024];
    let mut dialog: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    dialog.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    dialog.lpstrFilter = filter.as_ptr();
    dialog.nFilterIndex = 1;
    dialog.lpstrFile = file.as_mut_ptr();
    dialog.nMaxFile = file.len() as u32;
    dialog.lpstrInitialDir = initial.as_ref().map_or(std::ptr::null(), |w| w.as_ptr());
    dialog.lpstrTitle = title.as_ptr();
    // OFN_NOCHANGEDIR: the game's working directory must not move.
    dialog.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
    // SAFETY: every pointer refers to a buffer that outlives the call.
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        return None;
    }
    let end = file.iter().position(|&c| c == 0).unwrap_or(file.len());
    (end > 0).then(|| PathBuf::from(String::from_utf16_lossy(&file[..end])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn shutdown_blocks_new_dialogs_and_requires_the_existing_worker_to_finish() {
        let mut worker = DialogWorker::new();
        let (finish, waiting) = mpsc::channel();
        worker.start(move || waiting.recv().unwrap()).unwrap();
        assert!(!worker.stop());
        finish.send(()).unwrap();
        // Join here so the test can check the definite post-exit state.
        worker.thread.take().unwrap().join().unwrap();
        assert!(worker.stop());
        worker.start(|| panic!("started after shutdown")).unwrap();
        assert!(worker.thread.is_none());
    }
}
