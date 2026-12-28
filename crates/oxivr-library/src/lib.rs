//! The player's games: where they are, what they are called, and how SteamVR and the player see them.

pub mod files;
pub mod games;
#[cfg(windows)]
pub mod headset;
pub mod layout;
pub mod manifest;
#[cfg(windows)]
pub mod old;
#[cfg(windows)]
pub mod openvr;
pub mod pixels;
pub mod revive;
#[cfg(windows)]
pub mod running;
pub mod runtimes;
pub mod start;
pub mod steamvr;
#[cfg(windows)]
pub mod system;
pub mod texts;

#[cfg(test)]
mod temp {
    use std::fs;
    use std::path::{Path, PathBuf};

    /// An empty folder for one test, removed at its end.
    pub struct Temp(PathBuf);

    impl Temp {
        pub fn new(test: &str) -> Self {
            let name = format!("oxivr-library-{}-{test}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        /// Writes a file and the folders above it.
        pub fn write(&self, path: &str, content: impl AsRef<[u8]>) -> PathBuf {
            let path = self.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, content).unwrap();
            path
        }
    }

    impl std::ops::Deref for Temp {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}
