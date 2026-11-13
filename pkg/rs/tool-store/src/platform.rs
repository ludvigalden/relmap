//! The host platform: operating system, architecture and, on Linux, the
//! C library, since a binary built for one does not run on the other.

use std::fmt;
use std::path::Path;

use crate::StoreError;

/// A supported operating system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    /// Linux.
    Linux,
    /// macOS.
    Macos,
}

/// A supported architecture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    /// x86-64.
    X64,
    /// 64-bit ARM.
    Arm64,
}

/// The C library of a Linux host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Libc {
    /// GNU libc.
    Gnu,
    /// musl.
    Musl,
}

/// The platform entries are built for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Platform {
    /// Operating system.
    pub os: Os,
    /// Architecture.
    pub arch: Arch,
    /// C library; `None` on macOS.
    pub libc: Option<Libc>,
}

impl Platform {
    /// The platform this process runs on. Anything but Linux and macOS
    /// on x86-64 or 64-bit ARM is refused.
    pub fn detect() -> Result<Self, StoreError> {
        let os = match std::env::consts::OS {
            "linux" => Os::Linux,
            "macos" => Os::Macos,
            other => {
                return Err(StoreError::new(
                    "platform-unsupported",
                    format!("the tool store supports Linux and macOS, not {other}"),
                ));
            }
        };
        let arch = match std::env::consts::ARCH {
            "x86_64" => Arch::X64,
            "aarch64" => Arch::Arm64,
            other => {
                return Err(StoreError::new(
                    "platform-unsupported",
                    format!("the tool store supports x86-64 and 64-bit ARM, not {other}"),
                ));
            }
        };
        let libc = (os == Os::Linux).then(detect_libc);
        Ok(Self { os, arch, libc })
    }

    /// The canonical operating-system name: `linux` or `macos`.
    pub fn os_name(&self) -> &'static str {
        match self.os {
            Os::Linux => "linux",
            Os::Macos => "macos",
        }
    }

    /// The canonical architecture name: `x64` or `arm64`.
    pub fn arch_name(&self) -> &'static str {
        match self.arch {
            Arch::X64 => "x64",
            Arch::Arm64 => "arm64",
        }
    }

    /// The C library's canonical name, `gnu` or `musl`; `None` on macOS.
    pub fn libc_name(&self) -> Option<&'static str> {
        match self.libc {
            Some(Libc::Gnu) => Some("gnu"),
            Some(Libc::Musl) => Some("musl"),
            None => None,
        }
    }

    /// `linux-x64`, `macos-arm64`: the platform without the C library.
    pub fn os_arch(&self) -> String {
        format!("{}-{}", self.os_name(), self.arch_name())
    }

    /// The full id used in store paths, keys and the lock:
    /// `linux-x64-gnu`, `linux-arm64-musl`, `macos-arm64`.
    pub fn id(&self) -> String {
        match self.libc {
            Some(Libc::Gnu) => format!("{}-gnu", self.os_arch()),
            Some(Libc::Musl) => format!("{}-musl", self.os_arch()),
            None => self.os_arch(),
        }
    }

    /// The target triple most upstreams name their assets by.
    pub fn triple(&self) -> String {
        let arch = match self.arch {
            Arch::X64 => "x86_64",
            Arch::Arm64 => "aarch64",
        };
        match (self.os, self.libc) {
            (Os::Macos, _) => format!("{arch}-apple-darwin"),
            (Os::Linux, Some(Libc::Musl)) => format!("{arch}-unknown-linux-musl"),
            (Os::Linux, _) => format!("{arch}-unknown-linux-gnu"),
        }
    }
}

impl fmt::Display for Platform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.id())
    }
}

/// The C library the system's own programs are linked against: the
/// program interpreter of a system binary names it. A host with both
/// loaders installed is thereby told apart; with no readable binary the
/// loader files decide, and GNU libc is the fallback.
fn detect_libc() -> Libc {
    for exe in ["/bin/sh", "/usr/bin/env", "/bin/ls"] {
        if let Some(interp) = elf_interp(Path::new(exe)) {
            if interp.contains("ld-musl") {
                return Libc::Musl;
            }
            if interp.contains("ld-linux") || interp.contains("ld64") {
                return Libc::Gnu;
            }
        }
    }
    let musl_loader = std::fs::read_dir("/lib").is_ok_and(|dir| {
        dir.flatten()
            .any(|entry| entry.file_name().to_string_lossy().starts_with("ld-musl-"))
    });
    if musl_loader { Libc::Musl } else { Libc::Gnu }
}

/// The `PT_INTERP` string of a little-endian ELF64 file.
fn elf_interp(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.get(..6)? != b"\x7fELF\x02\x01" {
        return None;
    }
    let u16_at = |at: usize| Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
    let u64_at = |at: usize| Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?));
    let phoff = usize::try_from(u64_at(0x20)?).ok()?;
    let phentsize = usize::from(u16_at(0x36)?);
    let phnum = usize::from(u16_at(0x38)?);
    for index in 0..phnum {
        let header = phoff.checked_add(index.checked_mul(phentsize)?)?;
        if bytes.get(header..header + 4)? != 3u32.to_le_bytes() {
            continue;
        }
        let offset = usize::try_from(u64_at(header + 8)?).ok()?;
        let size = usize::try_from(u64_at(header + 0x20)?).ok()?;
        let raw = bytes.get(offset..offset.checked_add(size)?)?;
        let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
        return Some(String::from_utf8_lossy(&raw[..end]).into_owned());
    }
    None
}

/// The host's distribution, as its os-release file names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Distro {
    /// `ID`: `ubuntu`, `debian`, `alpine`.
    pub id: String,
    /// `VERSION_ID`: `22.04`, `12`, `3.20.1`.
    pub version: String,
}

impl Distro {
    /// Reads an os-release file; `None` when it names no `ID`.
    pub fn read(path: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(path).ok()?;
        let value = |key: &str| {
            text.lines().find_map(|line| {
                let rest = line.trim().strip_prefix(key)?.strip_prefix('=')?;
                Some(rest.trim().trim_matches(['"', '\'']).to_owned())
            })
        };
        Some(Self {
            id: value("ID")?,
            version: value("VERSION_ID").unwrap_or_default(),
        })
    }

    /// `ubuntu22.04`: the identifier and the version.
    pub fn full(&self) -> String {
        format!("{}{}", self.id, self.version)
    }

    /// `ubuntu2204`: the identifier and the version without its dots.
    pub fn compact(&self) -> String {
        format!("{}{}", self.id, self.version.replace('.', ""))
    }
}
