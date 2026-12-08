#![forbid(unsafe_code)]
// SPDX-License-Identifier: GPL-3.0-or-later
//! sigmaos-kernel-image — installed kernel inventory and pairing audit.
//!
//! Usage:
//!   sigmaos-kernel-image list [--boot DIR] [--modules DIR]
//!   sigmaos-kernel-image check [--boot DIR] [--modules DIR]
//!   sigmaos-kernel-image current
//!
//! Env: SIGMAOS_BOOT_DIR (default /boot), SIGMAOS_MODULES_DIR
//! (default /lib/modules).

use kernel_image as lib;
use std::path::PathBuf;
use std::process::Command;

fn usage() -> ! {
    eprintln!("usage: sigmaos-kernel-image <list|check|current> [--boot DIR] [--modules DIR]");
    std::process::exit(2);
}

fn boot_dir() -> PathBuf {
    std::env::var("SIGMAOS_BOOT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/boot"))
}

fn modules_dir() -> PathBuf {
    std::env::var("SIGMAOS_MODULES_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/lib/modules"))
}

fn running_release() -> Option<String> {
    Command::new("uname")
        .arg("-r")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        usage();
    }
    let cmd = args[1].as_str();
    let mut boot = boot_dir();
    let mut modules = modules_dir();
    let mut i = 2;
    while i < args.len() {
        match args[i].as_str() {
            "--boot" if i + 1 < args.len() => {
                boot = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--modules" if i + 1 < args.len() => {
                modules = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            other => {
                eprintln!("unknown option: {other}");
                usage();
            }
        }
    }

    if cmd == "current" {
        match running_release() {
            Some(r) => println!("{r}"),
            None => {
                eprintln!("uname -r failed");
                std::process::exit(1);
            }
        }
        return;
    }

    let running = running_release();
    let audit = match lib::audit(&boot, &modules, running.as_deref()) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    };

    match cmd {
        "list" => {
            println!(
                "{:<24} {:<5} {:<5} {:<7} initrd  config",
                "version", "run", "mod", "cfg"
            );
            for k in &audit.kernels {
                println!(
                    "{:<24} {:<5} {:<5} {:<7} {}  {}",
                    k.version,
                    if k.is_running { "yes" } else { "" },
                    if k.has_modules { "yes" } else { "no" },
                    if k.config.is_some() { "yes" } else { "no" },
                    k.initrd
                        .as_ref()
                        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                        .unwrap_or_else(|| "-".into()),
                    k.config
                        .as_ref()
                        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                        .unwrap_or_else(|| "-".into()),
                );
            }
            if let Some(n) = lib::newest(&audit) {
                println!("\nnewest: {}", n.version);
            }
        }
        "check" => {
            let mut issues = 0;
            for k in &audit.kernels {
                if k.initrd.is_none() {
                    println!("WARN {}: no initramfs image", k.version);
                    issues += 1;
                }
                if !k.has_modules {
                    println!("WARN {}: no /lib/modules directory", k.version);
                    issues += 1;
                }
            }
            for p in &audit.orphan_initrds {
                println!(
                    "WARN orphan initrd: {}",
                    p.file_name().unwrap().to_string_lossy()
                );
                issues += 1;
            }
            for v in &audit.orphan_modules {
                println!("WARN orphan modules dir: {v}");
                issues += 1;
            }
            if issues == 0 {
                println!(
                    "ok: {} kernels, all pairings consistent",
                    audit.kernels.len()
                );
            } else {
                println!("{issues} issue(s) found");
                std::process::exit(1);
            }
        }
        _ => usage(),
    }
}
