//! LwLaF has this plugin built in: the frontend's calls reach it, and Rust through [`DialogExt`].

use lwlaf::dialog::{FileDialog, Filter, MessageDialog};
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use tauri::plugin::TauriPlugin;
use tauri::{Manager, Runtime, Wry};

pub fn init<R: tauri::Runtime>() -> TauriPlugin<R> {
    TauriPlugin::built_in()
}

/// A picked file or folder.
#[derive(Debug, Clone)]
pub struct FilePath(PathBuf);

impl FilePath {
    pub fn into_path(self) -> tauri::Result<PathBuf> {
        Ok(self.0)
    }

    pub fn as_path(&self) -> Option<&Path> {
        Some(&self.0)
    }
}

impl std::fmt::Display for FilePath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0.display())
    }
}

impl tauri::serde::Serialize for FilePath {
    fn serialize<S: tauri::serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0.to_string_lossy())
    }
}

pub struct Dialog<R: Runtime = Wry> {
    app: lwlaf::App,
    runtime: PhantomData<fn() -> R>,
}

pub trait DialogExt<R: Runtime> {
    fn dialog(&self) -> Dialog<R>;
}

impl<R: Runtime, M: Manager<R>> DialogExt<R> for M {
    fn dialog(&self) -> Dialog<R> {
        Dialog { app: self.app_handle().lwlaf().clone(), runtime: PhantomData }
    }
}

impl<R: Runtime> Dialog<R> {
    pub fn file(&self) -> FileDialogBuilder<R> {
        FileDialogBuilder { app: self.app.clone(), options: FileDialog::default(), runtime: PhantomData }
    }

    pub fn message(&self, text: impl Into<String>) -> MessageDialogBuilder {
        MessageDialogBuilder(MessageDialog { message: text.into(), ..Default::default() })
    }
}

pub struct FileDialogBuilder<R: Runtime = Wry> {
    app: lwlaf::App,
    options: FileDialog,
    runtime: PhantomData<fn() -> R>,
}

fn failed<T>(result: Result<Option<T>, String>) -> Option<T> {
    result.unwrap_or_else(|e| {
        eprintln!("dialog: {e}");
        None
    })
}

impl<R: Runtime> FileDialogBuilder<R> {
    pub fn set_title(mut self, title: impl Into<String>) -> Self {
        self.options.title = title.into();
        self
    }

    pub fn set_directory(mut self, folder: impl AsRef<Path>) -> Self {
        self.options.default_path = folder.as_ref().to_string_lossy().into_owned();
        self
    }

    pub fn set_file_name(mut self, name: impl AsRef<str>) -> Self {
        let folder = Path::new(&self.options.default_path);
        self.options.default_path = folder.join(name.as_ref()).to_string_lossy().into_owned();
        self
    }

    pub fn add_filter(mut self, name: impl Into<String>, extensions: &[&str]) -> Self {
        self.options
            .filters
            .push(Filter { name: name.into(), extensions: extensions.iter().map(|e| e.to_string()).collect() });
        self
    }

    fn pick(mut self, multiple: bool, directory: bool) -> Option<Vec<FilePath>> {
        (self.options.multiple, self.options.directory) = (multiple, directory);
        let picked = failed(lwlaf::dialog::open(&self.options))?;
        // What the user picked is theirs to hand to the page, as a dialog opened from there would.
        for path in &picked {
            self.app.grant_path(path, directory);
        }
        Some(picked.into_iter().map(FilePath).collect())
    }

    pub fn blocking_pick_file(self) -> Option<FilePath> {
        self.pick(false, false)?.into_iter().next()
    }

    pub fn blocking_pick_files(self) -> Option<Vec<FilePath>> {
        self.pick(true, false)
    }

    pub fn blocking_pick_folder(self) -> Option<FilePath> {
        self.pick(false, true)?.into_iter().next()
    }

    pub fn blocking_save_file(self) -> Option<FilePath> {
        let path = failed(lwlaf::dialog::save(&self.options))?;
        self.app.grant_path(&path, false);
        Some(FilePath(path))
    }

    pub fn pick_file(self, then: impl FnOnce(Option<FilePath>) + Send + 'static) {
        std::thread::spawn(move || then(self.blocking_pick_file()));
    }

    pub fn pick_files(self, then: impl FnOnce(Option<Vec<FilePath>>) + Send + 'static) {
        std::thread::spawn(move || then(self.blocking_pick_files()));
    }

    pub fn pick_folder(self, then: impl FnOnce(Option<FilePath>) + Send + 'static) {
        std::thread::spawn(move || then(self.blocking_pick_folder()));
    }

    pub fn save_file(self, then: impl FnOnce(Option<FilePath>) + Send + 'static) {
        std::thread::spawn(move || then(self.blocking_save_file()));
    }
}

#[derive(Debug, Clone, Copy)]
pub enum MessageDialogKind {
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, Copy)]
pub enum MessageDialogButtons {
    Ok,
    OkCancel,
    YesNo,
}

pub struct MessageDialogBuilder(MessageDialog);

impl MessageDialogBuilder {
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.0.title = title.into();
        self
    }

    pub fn kind(mut self, kind: MessageDialogKind) -> Self {
        self.0.kind = match kind {
            MessageDialogKind::Info => "info",
            MessageDialogKind::Warning => "warning",
            MessageDialogKind::Error => "error",
        }
        .into();
        self
    }

    pub fn buttons(mut self, buttons: MessageDialogButtons) -> Self {
        self.0.buttons = match buttons {
            MessageDialogButtons::Ok => "ok",
            MessageDialogButtons::OkCancel => "okCancel",
            MessageDialogButtons::YesNo => "yesNo",
        }
        .into();
        self
    }

    /// True for OK or Yes; false also when no dialog could be shown, so a failure never reads as consent.
    pub fn blocking_show(self) -> bool {
        lwlaf::dialog::message(&self.0).unwrap_or_else(|e| {
            eprintln!("dialog: {e}");
            false
        })
    }

    pub fn show(self, then: impl FnOnce(bool) + Send + 'static) {
        std::thread::spawn(move || then(self.blocking_show()));
    }
}
