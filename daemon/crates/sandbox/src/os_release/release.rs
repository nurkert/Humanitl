//! The distribution and its version, as far as Humanitl knows which packages
//! it ships (GitHub #321).
//!
//! [`PackageManager`] says how a package is installed here, not whether there
//! is one. A command for a package the distribution does not have leads
//! nowhere, so the isolation level "Own kernel" asks [`Distribution`] first.
//! The rule of the parent module holds: the file selects a variant, and the
//! only thing kept from it are numbers.

use std::path::Path;

use super::{OS_RELEASE_FALLBACK_PATH, OS_RELEASE_PATH, PackageManager, read_capped, values};

/// A distribution whose packages Humanitl knows. A relative that only names
/// one of them in `ID_LIKE` numbers its versions on its own and is
/// [`Release::Other`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Release {
    /// Debian with its version; `None` for testing and unstable, which name
    /// none.
    Debian(Option<u32>),
    /// Ubuntu, year and month.
    Ubuntu(u32, u32),
    /// Fedora.
    Fedora,
    /// Arch Linux.
    Arch,
    /// openSUSE.
    OpenSuse,
    /// Any other.
    Other,
}

/// The distribution of a computer: how it installs, and which one it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Distribution {
    /// The package manager.
    pub manager: PackageManager,
    /// Which one it is.
    pub release: Release,
}

impl Distribution {
    /// The distribution of this computer.
    #[must_use]
    pub fn detect() -> Self {
        Self::from_files(&[OS_RELEASE_PATH, OS_RELEASE_FALLBACK_PATH])
    }

    /// From the first of `candidates` that can be read, as
    /// [`PackageManager::from_files`].
    #[must_use]
    pub fn from_files<P: AsRef<Path>>(candidates: &[P]) -> Self {
        let text = candidates
            .iter()
            .find_map(|candidate| read_capped(candidate.as_ref()))
            .unwrap_or_default();
        Self::from_os_release(&text)
    }

    /// From the text of an `os-release`.
    #[must_use]
    pub fn from_os_release(text: &str) -> Self {
        let [id, version] = values(text, ["ID", "VERSION_ID"]);
        let version = version.unwrap_or_default();
        let (major, minor) = version.split_once('.').unwrap_or((&version, ""));
        let major: Option<u32> = major.parse().ok();
        let release = match id.unwrap_or_default().to_ascii_lowercase().as_str() {
            "debian" => Release::Debian(major),
            "ubuntu" => major
                .zip(minor.parse().ok())
                .map_or(Release::Other, |(year, month)| Release::Ubuntu(year, month)),
            "fedora" => Release::Fedora,
            "arch" => Release::Arch,
            id if id.starts_with(super::OPENSUSE_PREFIX) => Release::OpenSuse,
            _ => Release::Other,
        };
        Self {
            manager: PackageManager::from_os_release(text),
            release,
        }
    }
}

impl std::fmt::Display for Release {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Debian(Some(version)) => write!(f, "Debian {version}"),
            Self::Debian(None) => f.write_str("Debian"),
            Self::Ubuntu(year, month) => write!(f, "Ubuntu {year}.{month:02}"),
            Self::Fedora => f.write_str("Fedora"),
            Self::Arch => f.write_str("Arch Linux"),
            Self::OpenSuse => f.write_str("openSUSE"),
            Self::Other => f.write_str("this system"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The number of the version decides, never a name in the file, and a
    /// relative is not taken for the distribution it descends from.
    #[test]
    fn the_file_selects_a_release() {
        for (text, release, shown) in [
            (
                "ID=debian\nVERSION_ID=\"13\"\n",
                Release::Debian(Some(13)),
                "Debian 13",
            ),
            (
                "ID=debian\nVERSION_CODENAME=forky\n",
                Release::Debian(None),
                "Debian",
            ),
            (
                "ID=ubuntu\nID_LIKE=debian\nVERSION_ID=\"24.04\"\n",
                Release::Ubuntu(24, 4),
                "Ubuntu 24.04",
            ),
            ("ID=fedora\nVERSION_ID=44\n", Release::Fedora, "Fedora"),
            ("ID=arch\n", Release::Arch, "Arch Linux"),
            (
                "ID=\"opensuse-tumbleweed\"\nVERSION_ID=\"20261201\"\n",
                Release::OpenSuse,
                "openSUSE",
            ),
            (
                "ID=linuxmint\nID_LIKE=\"ubuntu debian\"\nVERSION_ID=\"22.1\"\n",
                Release::Other,
                "this system",
            ),
            ("", Release::Other, "this system"),
        ] {
            let found = Distribution::from_os_release(text);
            assert_eq!(found.release, release, "{text}");
            assert_eq!(found.release.to_string(), shown);
            assert_eq!(found.manager, PackageManager::from_os_release(text));
        }
    }
}
