//! Host capability detection. Values that cannot be determined are reported as
//! unknown rather than guessed.
use serde::Serialize;
use std::path::Path;
use sysinfo::{Disks, System};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Ok,
    Warn,
    Fail,
}

#[derive(Debug, Clone, Serialize)]
pub struct Check {
    pub id: &'static str,
    pub label: &'static str,
    pub status: Status,
    pub detail: String,
    /// What the user can do about it.
    pub fix: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Acceleration {
    pub hypervisor: &'static str,
    pub available: bool,
    pub detail: String,
    pub fix: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct HostReport {
    pub os: String,
    pub arch: &'static str,
    pub cpu: String,
    pub cores: usize,
    pub ram_total_mb: u64,
    pub ram_available_mb: u64,
    pub disk_free_mb: Option<u64>,
    pub gpus: Vec<String>,
    /// Android ABI this host runs with hardware virtualization.
    pub native_abi: &'static str,
    pub acceleration: Acceleration,
    pub checks: Vec<Check>,
}

pub fn native_abi() -> &'static str {
    if std::env::consts::ARCH == "aarch64" { "arm64-v8a" } else { "x86_64" }
}

/// Mebibytes free on the filesystem holding `path`.
pub fn disk_free_mb(path: &Path) -> Option<u64> {
    let disks = Disks::new_with_refreshed_list();
    disks
        .iter()
        .filter(|d| path.starts_with(d.mount_point()))
        .max_by_key(|d| d.mount_point().as_os_str().len())
        .map(|d| d.available_space() >> 20)
}

/// Blocking: may spawn short-lived system tools. Call from a blocking context.
pub fn detect(data_root: &Path, emulator: Option<&Path>) -> HostReport {
    let mut sys = System::new();
    sys.refresh_memory();
    sys.refresh_cpu_all();
    let cores = sys.cpus().len();
    let cpu = sys.cpus().first().map(|c| c.brand().trim().to_string()).unwrap_or_default();
    let ram_total_mb = sys.total_memory() >> 20;
    let ram_available_mb = sys.available_memory() >> 20;
    let disk_free = disk_free_mb(data_root);
    let acceleration = acceleration(emulator);

    let mut checks = vec![Check {
        id: "acceleration",
        label: "Hardware virtualization",
        status: if acceleration.available { Status::Ok } else { Status::Fail },
        detail: acceleration.detail.clone(),
        fix: acceleration.fix.clone(),
    }];
    let arch_ok = matches!(std::env::consts::ARCH, "x86_64" | "aarch64");
    // Google publishes no Android Emulator build for these two hosts.
    let no_emulator = std::env::consts::ARCH == "aarch64" && cfg!(any(target_os = "linux", windows));
    checks.push(Check {
        id: "cpu",
        label: "Processor",
        status: if !arch_ok || no_emulator { Status::Fail } else if cores < 4 { Status::Warn } else { Status::Ok },
        detail: format!("{cpu} · {cores} logical cores · {}", std::env::consts::ARCH),
        fix: if no_emulator {
            Some("Google does not publish the Android Emulator for ARM64 Linux or Windows hosts. Use an x86_64 PC or an Apple Silicon Mac.".into())
        } else if !arch_ok {
            Some("A 64-bit x86 or ARM processor is required.".into())
        } else if cores < 4 {
            Some("Give devices one or two cores and run one at a time.".into())
        } else {
            None
        },
    });
    checks.push(Check {
        id: "memory",
        label: "Memory",
        status: match ram_total_mb {
            0..=3900 => Status::Fail,
            3901..=7800 => Status::Warn,
            _ => Status::Ok,
        },
        detail: format!("{ram_available_mb} MB available of {ram_total_mb} MB"),
        fix: (ram_total_mb <= 7800)
            .then(|| "8 GB or more is recommended. Use the Low-memory profile and close other applications.".into()),
    });
    checks.push(Check {
        id: "storage",
        label: "Storage",
        status: match disk_free {
            None => Status::Warn,
            Some(0..=6_000) => Status::Fail,
            Some(6_001..=16_000) => Status::Warn,
            _ => Status::Ok,
        },
        detail: disk_free
            .map(|m| format!("{} GB free for devices and images", m >> 10))
            .unwrap_or_else(|| "Free space could not be determined".into()),
        fix: disk_free
            .is_some_and(|m| m <= 16_000)
            .then(|| "One system image plus a device needs roughly 6–10 GB. Free up space or move NEXDROID_HOME.".into()),
    });
    let gpus = gpus();
    checks.push(Check {
        id: "gpu",
        label: "Graphics",
        status: if gpus.is_empty() { Status::Warn } else { Status::Ok },
        detail: if gpus.is_empty() { "No GPU detected; devices will use software rendering".into() } else { gpus.join(", ") },
        fix: gpus.is_empty().then(|| "Install your GPU vendor's driver for hardware-accelerated graphics.".into()),
    });

    HostReport {
        os: System::long_os_version().unwrap_or_else(|| std::env::consts::OS.into()),
        arch: std::env::consts::ARCH,
        cpu,
        cores,
        ram_total_mb,
        ram_available_mb,
        disk_free_mb: disk_free,
        gpus,
        native_abi: native_abi(),
        acceleration,
        checks,
    }
}

/// The emulator's own probe is authoritative once installed; before that we use
/// the operating system's.
pub fn acceleration(emulator: Option<&Path>) -> Acceleration {
    let mut a = os_acceleration();
    if let Some(exe) = emulator.filter(|p| p.exists())
        && let Ok(out) = quiet(exe).arg("-accel-check").output()
        && let Some((code, msg)) = parse_accel_check(&String::from_utf8_lossy(&out.stdout))
    {
        a.available = code == 0;
        a.detail = msg;
        if a.available {
            a.fix = None;
        } else if a.fix.is_none() {
            a.fix = Some(default_fix().into());
        }
    }
    a
}

fn parse_accel_check(out: &str) -> Option<(i32, String)> {
    let mut lines = out.lines().map(str::trim).skip_while(|l| *l != "accel:").skip(1);
    let code = lines.next()?.parse().ok()?;
    let msg = lines.take_while(|l| *l != "accel").collect::<Vec<_>>().join(" ");
    Some((code, msg))
}

/// A command that does not flash a console window on Windows.
pub(crate) fn quiet(exe: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    #[allow(unused_mut)]
    let mut c = std::process::Command::new(exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c
}

#[cfg(target_os = "linux")]
fn default_fix() -> &'static str {
    "Enable Intel VT-x or AMD-V in your firmware settings, then load the KVM module (sudo modprobe kvm_intel or kvm_amd)."
}
#[cfg(target_os = "macos")]
fn default_fix() -> &'static str {
    "Hypervisor.framework is unavailable. Virtual machines without nested virtualization cannot run Android at full speed."
}
#[cfg(windows)]
fn default_fix() -> &'static str {
    "Enable virtualization in your firmware settings, then turn on \"Windows Hypervisor Platform\" in Windows Features and restart."
}

#[cfg(target_os = "linux")]
fn os_acceleration() -> Acceleration {
    let info = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let cpu_flag = std::env::consts::ARCH != "x86_64"
        || info.split_whitespace().any(|w| w == "vmx" || w == "svm");
    let kvm = Path::new("/dev/kvm");
    let (available, detail, fix) = if !kvm.exists() {
        if cpu_flag {
            (false, "The processor supports virtualization but /dev/kvm does not exist".to_string(), Some(default_fix().to_string()))
        } else {
            (
                false,
                "The processor does not expose VT-x or AMD-V".to_string(),
                Some("Enable virtualization in your firmware settings. If this is itself a virtual machine, enable nested virtualization on its host.".to_string()),
            )
        }
    } else if std::fs::OpenOptions::new().read(true).write(true).open(kvm).is_err() {
        (
            false,
            "/dev/kvm exists but your account may not use it".to_string(),
            Some("Run: sudo usermod -aG kvm $USER — then sign out and back in.".to_string()),
        )
    } else {
        (true, "KVM is ready".to_string(), None)
    };
    Acceleration { hypervisor: "KVM", available, detail, fix }
}

#[cfg(target_os = "macos")]
fn os_acceleration() -> Acceleration {
    let ok = quiet("/usr/sbin/sysctl")
        .args(["-n", "kern.hv_support"])
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "1");
    Acceleration {
        hypervisor: "Hypervisor.framework",
        available: ok,
        detail: if ok { "Hypervisor.framework is ready".into() } else { "Hypervisor.framework is not available".into() },
        fix: (!ok).then(|| default_fix().into()),
    }
}

#[cfg(windows)]
fn powershell(script: &str) -> String {
    quiet("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

#[cfg(windows)]
fn os_acceleration() -> Acceleration {
    let ok = powershell("(Get-CimInstance Win32_ComputerSystem).HypervisorPresent").eq_ignore_ascii_case("true");
    Acceleration {
        hypervisor: "Windows Hypervisor Platform",
        available: ok,
        detail: if ok {
            "A hypervisor is active. Install the Android Emulator for a definitive check".into()
        } else {
            "No active hypervisor was found".into()
        },
        fix: (!ok).then(|| default_fix().into()),
    }
}

#[cfg(target_os = "linux")]
fn gpus() -> Vec<String> {
    let mut found = Vec::new();
    for e in std::fs::read_dir("/sys/class/drm").into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.starts_with("card") || name.contains('-') {
            continue;
        }
        let read = |f: &str| std::fs::read_to_string(e.path().join("device").join(f)).unwrap_or_default();
        let vendor = match read("vendor").trim() {
            "0x10de" => "NVIDIA",
            "0x1002" => "AMD",
            "0x8086" => "Intel",
            "" => continue,
            _ => "GPU",
        };
        found.push(format!("{vendor} ({})", read("device").trim()));
    }
    found.sort();
    found
}

#[cfg(target_os = "macos")]
fn gpus() -> Vec<String> {
    let out = quiet("/usr/sbin/system_profiler").args(["SPDisplaysDataType"]).output();
    let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    text.lines().filter_map(|l| l.trim().strip_prefix("Chipset Model: ")).map(String::from).collect()
}

#[cfg(windows)]
fn gpus() -> Vec<String> {
    powershell("(Get-CimInstance Win32_VideoController).Name")
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_emulator_accel_check() {
        let bad = "accel:\n3\nKVM requires a CPU that supports vmx or svm\naccel\n";
        assert_eq!(parse_accel_check(bad).unwrap(), (3, "KVM requires a CPU that supports vmx or svm".into()));
        assert_eq!(parse_accel_check("accel:\n0\nKVM is usable\naccel").unwrap().0, 0);
        assert!(parse_accel_check("nonsense").is_none());
    }

    #[test]
    fn failed_checks_always_explain_a_fix() {
        let r = detect(Path::new("/"), None);
        assert!(r.cores > 0 && r.ram_total_mb > 0);
        for c in r.checks.iter().filter(|c| c.status == Status::Fail) {
            assert!(c.fix.is_some(), "{} has no fix", c.id);
        }
    }
}
