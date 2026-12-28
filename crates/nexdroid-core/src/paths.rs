use crate::error::Result;
use std::path::{Path, PathBuf};

/// All NEXDROID state lives below one root so it can be backed up or removed.
#[derive(Debug, Clone)]
pub struct Paths {
    pub root: PathBuf,
}

impl Paths {
    /// `NEXDROID_HOME` wins, then the per-user data directory of the OS.
    pub fn resolve() -> Result<Self> {
        let root = std::env::var_os("NEXDROID_HOME")
            .map(PathBuf::from)
            .or_else(|| dirs::data_local_dir().map(|d| d.join("nexdroid")))
            .ok_or_else(|| crate::Error::invalid("No user data directory; set NEXDROID_HOME"))?;
        Self::at(root)
    }

    pub fn at(root: impl AsRef<Path>) -> Result<Self> {
        let root = std::path::absolute(root.as_ref())?;
        let p = Paths { root };
        for d in [p.avd(), p.downloads(), p.media(), p.backups(), p.reports()] {
            std::fs::create_dir_all(d)?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&p.root, std::fs::Permissions::from_mode(0o700))?;
        }
        Ok(p)
    }

    pub fn db(&self) -> PathBuf {
        self.root.join("nexdroid.db")
    }
    pub fn default_sdk(&self) -> PathBuf {
        self.root.join("sdk")
    }
    pub fn avd(&self) -> PathBuf {
        self.root.join("avd")
    }
    pub fn downloads(&self) -> PathBuf {
        self.root.join("downloads")
    }
    pub fn media(&self) -> PathBuf {
        self.root.join("media")
    }
    pub fn backups(&self) -> PathBuf {
        self.root.join("backups")
    }
    pub fn reports(&self) -> PathBuf {
        self.root.join("reports")
    }
    pub fn device_dir(&self, id: &str) -> PathBuf {
        self.avd().join(format!("{}.avd", avd_name(id)))
    }
    pub fn device_ini(&self, id: &str) -> PathBuf {
        self.avd().join(format!("{}.ini", avd_name(id)))
    }
}

pub fn avd_name(id: &str) -> String {
    format!("nexdroid_{id}")
}
