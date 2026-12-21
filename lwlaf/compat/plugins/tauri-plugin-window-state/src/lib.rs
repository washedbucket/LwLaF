//! Each window's place and size are kept between runs.

use tauri::Runtime;
use tauri::plugin::TauriPlugin;

#[derive(Default)]
pub struct Builder;

impl Builder {
    pub fn new() -> Builder {
        Builder
    }

    pub fn build<R: Runtime>(self) -> TauriPlugin<R> {
        TauriPlugin::configure(|builder| builder.window_state(true))
    }
}
