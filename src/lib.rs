#![forbid(unsafe_code)]
// SPDX-License-Identifier: GPL-3.0-or-later
//! SigmaOS-kernel-image: installed-kernel inventory and boot-pairing audit.
//!
//! Scans a boot directory for kernel images (`vmlinuz-*`, `vmlinux-*`,
//! `bzImage-*`), pairs them with initramfs images and config files, and
//! cross-checks `/lib/modules/<version>` — the checks `kernel-install`,
//! `dkms`, and bootloader generators rely on.

use std::cmp::Ordering;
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

fn directory_entries(path: &Path) -> Result<Vec<fs::DirEntry>, Error> {
    let entries = fs::read_dir(path).map_err(|source| Error::Io {
        path: path.to_path_buf(),
        source,
    })?;
    entries
        .map(|entry| {
            entry.map_err(|source| Error::Io {
                path: path.to_path_buf(),
                source,
            })
        })
        .collect()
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
    let mut entries = directory_entries(boot_dir)?;
    entries.sort_by_key(|entry| entry.file_name());

    // version -> paths
    let mut images: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut initrds: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    let mut configs: BTreeMap<String, PathBuf> = BTreeMap::new();

    for entry in &entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_image(&name) {
            if let Some(v) = version_of(&name, IMAGE_PREFIXES) {
                images.entry(v).or_insert_with(|| boot_dir.join(&name));
            }
        } else if is_initrd(&name) {
            if let Some(v) = version_of(&name, INITRD_PATTERNS) {
                initrds.entry(v).or_default().push(boot_dir.join(&name));
            }
        } else if let Some(v) = name.strip_prefix("config-") {
            if !v.is_empty() {
                configs
                    .entry(v.to_string())
                    .or_insert_with(|| boot_dir.join(&name));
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
        let modules_path = modules_dir.join(version);
        let has_modules = match fs::metadata(&modules_path) {
            Ok(metadata) => metadata.is_dir(),
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => false,
            Err(source) => {
                return Err(Error::Io {
                    path: modules_path,
                    source,
                });
            }
        };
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
    let mut module_entries = directory_entries(modules_dir)?;
    module_entries.sort_by_key(|entry| entry.file_name());
    let mut orphan_modules = Vec::new();
    for entry in module_entries {
        let path = entry.path();
        let is_directory = fs::metadata(&path)
            .map_err(|source| Error::Io {
                path: path.clone(),
                source,
            })?
            .is_dir();
        let version = entry.file_name().to_string_lossy().into_owned();
        if is_directory && !images.contains_key(&version) {
            orphan_modules.push(version);
        }
    }

    Ok(Audit {
        kernels,
        orphan_initrds,
        kernels_without_initrd,
        orphan_modules,
    })
}

/// Newest kernel version by natural version order, so numeric fields such
/// as `6.10` sort after `6.9`.
pub fn newest(audit: &Audit) -> Option<&Kernel> {
    audit
        .kernels
        .iter()
        .max_by(|a, b| natural_version_cmp(&a.version, &b.version))
}

fn natural_version_cmp(left: &str, right: &str) -> Ordering {
    let left_runs = version_runs(left);
    let right_runs = version_runs(right);
    for (a, b) in left_runs.iter().zip(&right_runs) {
        let a_numeric = a.bytes().all(|byte| byte.is_ascii_digit());
        let b_numeric = b.bytes().all(|byte| byte.is_ascii_digit());
        let order = match (a_numeric, b_numeric) {
            (true, true) => {
                let a = a.trim_start_matches('0');
                let b = b.trim_start_matches('0');
                a.len().cmp(&b.len()).then_with(|| a.cmp(b))
            }
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            (false, false) => a.cmp(b),
        };
        if order != Ordering::Equal {
            return order;
        }
    }
    left_runs.len().cmp(&right_runs.len())
}

fn version_runs(version: &str) -> Vec<&str> {
    let mut runs = Vec::new();
    let mut start = 0;
    let mut digit_kind = None;
    for (index, character) in version.char_indices() {
        if !character.is_ascii_alphanumeric() {
            if start < index {
                runs.push(&version[start..index]);
            }
            start = index + character.len_utf8();
            digit_kind = None;
            continue;
        }
        let is_digit = character.is_ascii_digit();
        if digit_kind.is_some_and(|kind| kind != is_digit) {
            runs.push(&version[start..index]);
            start = index;
        }
        digit_kind = Some(is_digit);
    }
    if start < version.len() {
        runs.push(&version[start..]);
    }
    runs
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
