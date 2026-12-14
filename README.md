# SigmaOS-kernel-image

Inventory and pairing audit for installed kernel images. The library scans a
boot directory for versioned kernel images, initramfs files, and configs, then
checks matching module directories. The CLI reports installed pairings; it
does not install, build, or boot kernels.

## Usage

```sh
sigmaos-kernel-image list [--boot DIR] [--modules DIR]
sigmaos-kernel-image check [--boot DIR] [--modules DIR]
sigmaos-kernel-image current
```

`SIGMAOS_BOOT_DIR` and `SIGMAOS_MODULES_DIR` override `/boot` and
`/lib/modules`. `check` exits nonzero when it finds missing initramfs or
module pairings, orphan initramfs files, or orphan module directories. A
directory read or metadata error is reported as an error rather than treated
as an empty inventory.

The library API is `audit`, which returns the kernel inventory and pairing
issues, and `newest`, which compares numeric version fields naturally.

## Build & Test

```sh
cargo build
cargo test
```
