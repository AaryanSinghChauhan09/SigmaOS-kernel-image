# SigmaOS kernel image inventory

## Role

This component audits the installed files that make up a bootable kernel
pairing. It reads a boot directory and a module directory and reports the
versioned kernel image, matching initramfs, optional config file, matching
module directory, and whether the version is currently running.

It is an inventory and consistency checker. It does not build kernels, install
packages, edit bootloader entries, or load a kernel.

## CLI

```sh
sigmaos-kernel-image list [--boot DIR] [--modules DIR]
sigmaos-kernel-image check [--boot DIR] [--modules DIR]
sigmaos-kernel-image current
```

By default, `list` and `check` scan `/boot` and `/lib/modules`. Set
`SIGMAOS_BOOT_DIR` or `SIGMAOS_MODULES_DIR` to inspect another root, or pass
the corresponding command-line option. `current` reports the running release
using `uname -r`.

`check` exits with status 1 when a kernel lacks an initramfs or module
directory, or when it finds an orphan initramfs or module directory. Missing
directories, unreadable entries, and metadata errors are reported as scan
errors; they are not reported as an empty or healthy inventory.

## Library API

- `audit(boot_dir, modules_dir, running)` builds the inventory and reports
  pairing issues. It returns an error if either directory cannot be scanned.
- `newest(audit)` selects the highest inventory version using numeric runs, so
  version `6.10` sorts after `6.9`.
- `version_of(name, prefixes)` extracts the suffix of a recognized filename.

Kernel image and config files that share a version are selected in sorted
filename order. Initramfs alternatives are retained in the audit, with the
first sorted filename used as the primary pairing.

## Limits

The checker validates names, file metadata, and directory pairings. It does
not inspect image contents, verify signatures, prove that an image can boot,
or compare versions using distribution-specific package rules. Run it against
the target root filesystem for an installation audit; scanning the live root
only describes the files visible there.
