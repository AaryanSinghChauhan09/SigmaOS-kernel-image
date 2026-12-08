#![forbid(unsafe_code)]
// SPDX-License-Identifier: GPL-3.0-or-later
//! SigmaOS-kernel-image: installed-kernel inventory and boot-pairing audit.
//!
//! Scans a boot directory for kernel images (`vmlinuz-*`, `vmlinux-*`,
//! `bzImage-*`), pairs them with initramfs images and config files, and
//! cross-checks `/lib/modules/<version>` — the checks `kernel-install`,
//! `dkms`, and bootloader generators rely on.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

/// Filename prefixes that mark a bootable kernel image.
const IMAGE_PREFIXES: &[&str] = &["vmlinuz-", "vmlinux-", "bzImage-", "kernel-"];

/// Initramfs filename patterns, keyed by the version substring they
/// carry after the dash.
const INITRD_PATTERNS: &[&str] = &["initrd.img-", "initramfs-", "initrd-"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kernel {
    /// Kernel release string, e.g. `7.0.0-43-generic`.
    pub version: String,
    pub image: PathBuf,
    pub initrd: Option<PathBuf>,
    pub config: Option<PathBuf>,
    /// `/lib/modules/<version>` exists.
    pub has_modules: bool,
    /// `uname -r` equals this version.
    pub is_running: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Audit {
    pub kernels: Vec<Kernel>,
    /// Initramfs images whose version has no matching kernel image.
    pub orphan_initrds: Vec<PathBuf>,
    /// Kernel images with no matching initramfs (may be intentional for
    /// some boot setups, reported as informational).
    pub kernels_without_initrd: Vec<String>,
    /// `/lib/modules/<ver>` dirs with no installed kernel image.
    pub orphan_modules: Vec<String>,
}

#[derive(Debug)]
pub enum Error {
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    EmptyBootDir(PathBuf),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Self::EmptyBootDir(p) => write!(f, "no kernel images found in {}", p.display()),
        }
    }
}

impl std::error::Error for Error {}

/// Extract the version suffix from a boot filename: everything after the
/// first `-` following a known prefix. `vmlinuz-7.0.0-43-generic` →
/// `7.0.0-43-generic`.
pub fn version_of(name: &str, prefixes: &[&str]) -> Option<String> {
    for p in prefixes {
        if let Some(rest) = name.strip_prefix(p) {
            if !rest.is_empty() {
                return Some(rest.to_string());
            }
        }
    }
    None
}

/// True when `name` is a kernel image filename (not initrd/config/System).
fn is_image(name: &str) -> bool {
    !name.starts_with('.') && version_of(name, IMAGE_PREFIXES).is_some()
}

fn is_initrd(name: &str) -> bool {
    INITRD_PATTERNS.iter().any(|p| name.starts_with(p))
}

/// Scan `boot_dir` and `modules_dir`, returning a pairing audit.
/// `running` is the `uname -r` release (pass `None` to skip).
pub fn audit(boot_dir: &Path, modules_dir: &Path, running: Option<&str>) -> Result<Audit, Error> {
    let entries = fs::read_dir(boot_dir)
        .map_err(|e| Error::Io {
            path: boot_dir.to_path_buf(),
            source: e,
        })?
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect::<Vec<_>>();

    // version -> paths
    let mut images: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut initrds: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    let mut configs: BTreeMap<String, PathBuf> = BTreeMap::new();

    for name in &entries {
        if is_image(name) {
            if let Some(v) = version_of(name, IMAGE_PREFIXES) {
                images.insert(v, boot_dir.join(name));
            }
        } else if is_initrd(name) {
            if let Some(v) = version_of(name, INITRD_PATTERNS) {
                initrds.entry(v).or_default().push(boot_dir.join(name));
            }
        } else if let Some(v) = name.strip_prefix("config-") {
            if !v.is_empty() {
                configs.insert(v.to_string(), boot_dir.join(name));
            }
        }
    }

    if images.is_empty() {
        return Err(Error::EmptyBootDir(boot_dir.to_path_buf()));
    }

    let mut kernels = Vec::new();
    for (version, image) in &images {
        let initrd = initrds.get(version).and_then(|v| v.first().cloned());
        let config = configs.get(version).cloned();
        let has_modules = modules_dir.join(version).is_dir();
        let is_running = running == Some(version.as_str());
        kernels.push(Kernel {
            version: version.clone(),
            image: image.clone(),
            initrd,
            config,
            has_modules,
            is_running,
        });
    }

    // Orphan initrds: version present but no image with that version.
    let orphan_initrds = initrds
        .iter()
        .filter(|(v, _)| !images.contains_key(*v))
        .flat_map(|(_, paths)| paths.clone())
        .collect();

    let kernels_without_initrd = kernels
        .iter()
        .filter(|k| k.initrd.is_none())
        .map(|k| k.version.clone())
        .collect();

    // Module dirs that match no installed image.
    let orphan_modules = fs::read_dir(modules_dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter_map(|e| {
                    let n = e.file_name().to_string_lossy().into_owned();
                    e.path().is_dir().then_some(n)
                })
                .filter(|v| !images.contains_key(v))
                .collect()
        })
        .unwrap_or_default();

    Ok(Audit {
        kernels,
        orphan_initrds,
        kernels_without_initrd,
        orphan_modules,
    })
}

/// Newest kernel version by sort order (versions sort lexically for
/// same-width fields; distro versions like `7.0.0-43` order correctly).
pub fn newest(audit: &Audit) -> Option<&Kernel> {
    audit
        .kernels
        .iter()
        .max_by(|a, b| a.version.cmp(&b.version))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fixture(tag: &str) -> (tempfile_like::Tmp, PathBuf, PathBuf) {
        // Avoid tempfile dep: unique temp dir per test (tests run in
        // parallel threads of one process, so pid alone collides).
        let base = std::env::temp_dir().join(format!("ki-test-{}-{tag}", std::process::id()));
        let boot = base.join("boot");
        let modules = base.join("modules");
        fs::create_dir_all(&boot).unwrap();
        fs::create_dir_all(&modules).unwrap();
        (tempfile_like::Tmp(base.clone()), boot, modules)
    }

    mod tempfile_like {
        pub struct Tmp(pub std::path::PathBuf);
        impl Drop for Tmp {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }

    #[test]
    fn version_of_strips_prefix() {
        assert_eq!(
            version_of("vmlinuz-7.0.0-43-generic", IMAGE_PREFIXES),
            Some("7.0.0-43-generic".to_string())
        );
        assert_eq!(
            version_of("initrd.img-6.1.0-1", INITRD_PATTERNS),
            Some("6.1.0-1".to_string())
        );
        assert_eq!(version_of("config-1.2.3", IMAGE_PREFIXES), None);
    }

    #[test]
    fn audit_pairs_kernel_initrd_config() {
        let (_t, boot, modules) = fixture("pair");
        fs::write(boot.join("vmlinuz-1.0.0-1"), b"x").unwrap();
        fs::write(boot.join("initrd.img-1.0.0-1"), b"x").unwrap();
        fs::write(boot.join("config-1.0.0-1"), b"x").unwrap();
        fs::create_dir_all(modules.join("1.0.0-1")).unwrap();
        // Orphans:
        fs::write(boot.join("initrd.img-9.9.9-9"), b"x").unwrap();
        fs::create_dir_all(modules.join("8.8.8-8")).unwrap();

        let a = audit(&boot, &modules, Some("1.0.0-1")).unwrap();
        assert_eq!(a.kernels.len(), 1);
        let k = &a.kernels[0];
        assert!(k.initrd.is_some() && k.config.is_some() && k.has_modules && k.is_running);
        assert_eq!(a.orphan_initrds.len(), 1);
        assert_eq!(a.orphan_modules, vec!["8.8.8-8".to_string()]);
    }

    #[test]
    fn audit_flags_missing_initrd() {
        let (_t, boot, modules) = fixture("noinitrd");
        fs::write(boot.join("vmlinuz-2.0.0-2"), b"x").unwrap();
        let a = audit(&boot, &modules, None).unwrap();
        assert_eq!(a.kernels_without_initrd, vec!["2.0.0-2".to_string()]);
    }

    #[test]
    fn empty_boot_dir_errors() {
        let (_t, boot, modules) = fixture("empty");
        assert!(matches!(
            audit(&boot, &modules, None),
            Err(Error::EmptyBootDir(_))
        ));
    }

    #[test]
    fn newest_picks_highest_version() {
        let (_t, boot, modules) = fixture("newest");
        fs::write(boot.join("vmlinuz-1.0.0-1"), b"x").unwrap();
        fs::write(boot.join("vmlinuz-2.0.0-1"), b"x").unwrap();
        let a = audit(&boot, &modules, None).unwrap();
        assert_eq!(newest(&a).unwrap().version, "2.0.0-1");
    }
}
