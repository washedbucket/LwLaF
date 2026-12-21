//! A plugin's build script: there is nothing to generate, as LwLaF reads permission names as they are written
//! (`<plugin>:default`, `<plugin>:allow-<command>`).

pub struct Builder<'a>(std::marker::PhantomData<&'a ()>);

impl<'a> Builder<'a> {
    pub fn new(_commands: &'a [&'a str]) -> Self {
        Builder(std::marker::PhantomData)
    }

    pub fn android_path(self, _: impl AsRef<std::path::Path>) -> Self {
        self
    }

    pub fn ios_path(self, _: impl AsRef<std::path::Path>) -> Self {
        self
    }

    pub fn global_api_script_path(self, _: impl AsRef<std::path::Path>) -> Self {
        self
    }

    pub fn build(self) {
        println!("cargo:rustc-check-cfg=cfg(desktop)");
        println!("cargo:rustc-check-cfg=cfg(mobile)");
        println!("cargo:rustc-cfg=desktop");
    }

    pub fn try_build(self) -> Result<(), Box<dyn std::error::Error>> {
        self.build();
        Ok(())
    }
}
