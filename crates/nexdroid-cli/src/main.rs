use clap::{Args, Parser, Subcommand};
use nexdroid_core::{
    Nexdroid, Result, automation,
    device::{Camera, DeviceSpec, Gpu, TEMPLATES},
    engine::StartOptions,
    events::Event,
    paths::Paths,
};
use std::{path::PathBuf, process::Stdio, time::Duration};

/// NEXDROID: create, run and test Android virtual devices.
#[derive(Parser)]
#[command(name = "nexdroid", version)]
struct Cli {
    /// Machine-readable output
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Check whether this computer can run Android devices
    Doctor,
    /// Manage Android components
    #[command(subcommand)]
    Sdk(SdkCmd),
    /// List devices
    List,
    /// Create a device
    Create(CreateArgs),
    /// Start a device
    Start {
        device: String,
        #[command(flatten)]
        opts: StartArgs,
    },
    /// Shut a device down
    Stop { device: String },
    /// Delete a device and its data
    Delete {
        device: String,
        /// Skip the confirmation
        #[arg(long)]
        yes: bool,
    },
    /// Copy a stopped device
    Clone { device: String, name: String },
    /// Save a stopped device to a file
    Backup { device: String },
    /// Create a device from a backup file
    Restore { file: PathBuf },
    /// Install an APK
    Install {
        device: String,
        apk: PathBuf,
        /// Grant all runtime permissions
        #[arg(long)]
        grant: bool,
    },
    /// List installed apps
    Apps {
        device: String,
        /// Include system apps
        #[arg(long)]
        all: bool,
    },
    /// Open an app
    Launch { device: String, package: String },
    /// Uninstall an app
    Uninstall { device: String, package: String },
    /// Save a screenshot
    Screenshot {
        device: String,
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
    /// Run a command in the device's shell
    Shell {
        device: String,
        #[arg(trailing_var_arg = true, required = true)]
        command: Vec<String>,
    },
    /// Follow the device log
    Logcat {
        device: String,
        /// Filters such as MyApp:D *:S
        #[arg(trailing_var_arg = true)]
        filter: Vec<String>,
    },
    /// Manage snapshots of a running device
    #[command(subcommand)]
    Snapshot(Snap),
    /// Simulate network conditions: wifi, slow, latency, unstable, offline
    Network { device: String, profile: String },
    /// Run a workflow file; exits with 1 if it fails
    Test {
        workflow: PathBuf,
        /// Repeat for several devices, one after the other
        #[arg(short, long, required = true)]
        device: Vec<String>,
    },
    /// Follows a booting device so that isolation is applied after --no-wait
    #[command(hide = true)]
    Supervise { device: String },
    /// Show recorded security-relevant actions
    Audit {
        #[arg(default_value_t = 50)]
        limit: u32,
    },
}

#[derive(Subcommand)]
enum SdkCmd {
    /// List available components
    List,
    /// Show the licences that apply
    Licenses,
    /// Record that you have read and accept a licence
    Accept { license: String },
    /// Install components, e.g. emulator platform-tools
    Install { components: Vec<String> },
    /// Remove a system image
    Remove { image: String },
}

#[derive(Subcommand)]
enum Snap {
    List { device: String },
    Save { device: String, name: String },
    Load { device: String, name: String },
    Delete { device: String, name: String },
}

#[derive(Args)]
struct StartArgs {
    /// Return as soon as the emulator is up
    #[arg(long)]
    no_wait: bool,
    /// Run without hardware virtualization (very slow)
    #[arg(long)]
    software_cpu: bool,
    /// Ignore the memory check
    #[arg(long)]
    force: bool,
    /// Resume from a snapshot
    #[arg(long)]
    snapshot: Option<String>,
    /// Give up after this many seconds
    #[arg(long, default_value_t = 1200)]
    timeout: u64,
}

#[derive(Args)]
struct CreateArgs {
    name: String,
    /// phone, large, tablet, low, performance or developer
    #[arg(short, long, default_value = "phone")]
    template: String,
    /// System image path; the newest installed one by default
    #[arg(short, long)]
    image: Option<String>,
    #[arg(long)]
    ram: Option<u32>,
    #[arg(long)]
    cores: Option<u32>,
    #[arg(long)]
    storage: Option<u32>,
    /// Render on the CPU instead of the GPU
    #[arg(long)]
    software_gpu: bool,
    /// Let apps reach services on this computer (weakens isolation)
    #[arg(long)]
    allow_host_access: bool,
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    if let Err(e) = run(cli).await {
        eprintln!("error: {e}");
        if let Some(h) = e.hint() {
            eprintln!("  fix: {h}");
        }
        std::process::exit(1);
    }
}

fn show<T: serde::Serialize>(json: bool, v: &T, text: impl FnOnce(&T) -> String) -> Result<()> {
    println!("{}", if json { serde_json::to_string_pretty(v)? } else { text(v) });
    Ok(())
}

fn confirm(q: &str) -> Result<bool> {
    eprint!("{q} [y/N] ");
    let mut s = String::new();
    std::io::stdin().read_line(&mut s)?;
    Ok(s.trim().eq_ignore_ascii_case("y"))
}

async fn run(cli: Cli) -> Result<()> {
    let nx = Nexdroid::open(Paths::resolve()?)?;
    let json = cli.json;
    let mut events = nx.bus.subscribe();
    tokio::spawn(async move {
        let mut last = String::new();
        while let Ok(e) = events.recv().await {
            match e {
                Event::DeviceNote { level, message, .. } => eprintln!("{level}: {message}"),
                Event::Install { component, stage, done, total } => {
                    let s = format!("{component}: {stage} {}%", (done * 100).checked_div(total).unwrap_or(0) / 10 * 10);
                    if s != last {
                        eprintln!("{s}");
                        last = s;
                    }
                }
                Event::RunStep { step, .. } => {
                    eprintln!("  {} {} ({} ms) {}", if step.passed { "pass" } else { "FAIL" }, step.title, step.ms, step.detail)
                }
                _ => {}
            }
        }
    });
    let ready = async |key: &str| -> Result<String> {
        let d = nx.resolve(key)?;
        nx.attach(&d.id).await?;
        nx.serial(&d.id)?;
        nx.wait_booted(&d.id, Duration::from_secs(1200)).await?;
        Ok(d.id)
    };

    match cli.cmd {
        Cmd::Doctor => {
            let r = nx.host().await;
            show(json, &r, |r| {
                let mut s = format!("{} ({})\n", r.os, r.arch);
                for c in &r.checks {
                    s += &format!("[{:?}] {}: {}\n", c.status, c.label, c.detail);
                    if let Some(f) = &c.fix {
                        s += &format!("       {f}\n");
                    }
                }
                s
            })?;
        }
        Cmd::Sdk(SdkCmd::List) => show(json, &nx.sdk.catalog().await?, |c| {
            c.components
                .iter()
                .map(|e| format!("{} {:<52} {:>5} MB  {}", if e.installed { "*" } else { " " }, e.component.path, e.component.size >> 20, e.component.name))
                .collect::<Vec<_>>()
                .join("\n")
        })?,
        Cmd::Sdk(SdkCmd::Licenses) => show(json, &nx.sdk.catalog().await?.licenses, |l| {
            l.iter().map(|l| format!("===== {} (accepted: {}) =====\n{}\n", l.id, l.accepted, l.text.trim())).collect()
        })?,
        Cmd::Sdk(SdkCmd::Accept { license }) => {
            nx.audited("user", "accept_license", &license, nx.sdk.accept_license(&license).await)?;
            println!("Accepted {license}");
        }
        Cmd::Sdk(SdkCmd::Install { components }) => {
            for c in components {
                nx.audited("user", "install_component", &c, nx.sdk.install(&c).await)?;
                println!("Installed {c}");
            }
        }
        Cmd::Sdk(SdkCmd::Remove { image }) => nx.sdk.uninstall(&image)?,
        Cmd::List => show(json, &nx.devices().await?, |v| {
            v.iter()
                .map(|d| {
                    let state = serde_json::to_value(&d.state).ok().and_then(|v| v["status"].as_str().map(String::from)).unwrap_or_default();
                    format!("{}  {:<28} Android {:<5} {:<9} {}", d.device.id, d.device.spec.name, d.android, state, d.serial.as_deref().unwrap_or(""))
                })
                .collect::<Vec<_>>()
                .join("\n")
        })?,
        Cmd::Create(c) => {
            let t = TEMPLATES.iter().find(|t| t.id == c.template).ok_or_else(|| nexdroid_core::Error::Invalid(format!("Unknown template {}", c.template)))?;
            let image = match c.image {
                Some(i) => i,
                None => nx.sdk.installed_images().first().map(|i| i.0.clone()).ok_or_else(|| {
                    nexdroid_core::Error::NotFound("No system image is installed; see: nexdroid sdk list".into())
                })?,
            };
            let d = nx.create(DeviceSpec {
                name: c.name,
                image,
                cores: c.cores.unwrap_or(t.cores),
                ram_mb: c.ram.unwrap_or(t.ram_mb),
                storage_mb: c.storage.unwrap_or(t.storage_mb),
                width: t.width,
                height: t.height,
                density: t.density,
                gpu: if c.software_gpu { Gpu::Software } else { Gpu::Auto },
                model: String::new(),
                audio: false,
                microphone: false,
                camera_back: Camera::Emulated,
                camera_front: Camera::Emulated,
                group: String::new(),
                allow_host_access: c.allow_host_access,
            })?;
            show(json, &d, |d| d.id.clone())?;
        }
        Cmd::Start { device, opts } => {
            let d = nx.resolve(&device)?;
            let o = StartOptions { allow_software_cpu: opts.software_cpu, ignore_resources: opts.force, snapshot: opts.snapshot, wipe: false };
            nx.start(&d.id, &o).await?;
            if opts.no_wait {
                // Host isolation is applied by whoever watches the boot, so
                // somebody must keep watching after this process exits.
                let mut c = std::process::Command::new(std::env::current_exe()?);
                c.args(["supervise", &d.id]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
                #[cfg(unix)]
                std::os::unix::process::CommandExt::process_group(&mut c, 0);
                c.spawn()?;
            } else {
                nx.wait_booted(&d.id, Duration::from_secs(opts.timeout)).await?;
            }
            println!("{}", nx.serial(&d.id)?);
        }
        Cmd::Stop { device } => println!("{}", nx.stop(&nx.resolve(&device)?.id).await?),
        Cmd::Delete { device, yes } => {
            let d = nx.resolve(&device)?;
            if yes || confirm(&format!("Delete \"{}\" and all its data?", d.spec.name))? {
                nx.audited("user", "delete_device", &d.id, nx.delete(&d.id))?;
            }
        }
        Cmd::Clone { device, name } => println!("{}", nx.clone_device(&nx.resolve(&device)?.id, &name).await?.id),
        Cmd::Backup { device } => println!("{}", nx.backup(&nx.resolve(&device)?.id).await?.display()),
        Cmd::Restore { file } => println!("{}", nx.audited("user", "restore_backup", &file.display().to_string(), nx.restore(&file).await)?.id),
        Cmd::Install { device, apk, grant } => {
            let id = ready(&device).await?;
            let i = nx.audited("user", "install_apk", &apk.display().to_string(), nx.install_apk(&id, &apk, grant).await)?;
            show(json, &i, |i| format!("Installed {} {}", i.package, i.version_name))?;
        }
        Cmd::Apps { device, all } => {
            let id = ready(&device).await?;
            let mut v = nx.adb().packages(&nx.serial(&id)?).await?;
            v.retain(|p| all || !p.system);
            show(json, &v, |v| v.iter().map(|p| p.name.clone()).collect::<Vec<_>>().join("\n"))?;
        }
        Cmd::Launch { device, package } => {
            let id = ready(&device).await?;
            println!("{}", nx.adb().launch(&nx.serial(&id)?, &package).await?);
        }
        Cmd::Uninstall { device, package } => {
            let id = ready(&device).await?;
            nx.audited("user", "uninstall_app", &package, nx.adb().uninstall(&nx.serial(&id)?, &package).await)?;
        }
        Cmd::Screenshot { device, out } => {
            let p = nx.screenshot(&ready(&device).await?).await?;
            let p = match out {
                Some(o) => {
                    std::fs::copy(&p, &o)?;
                    o
                }
                None => p,
            };
            println!("{}", p.display());
        }
        Cmd::Shell { device, command } => {
            let id = ready(&device).await?;
            let o = nx.adb().shell_line(&nx.serial(&id)?, &command.join(" "), 3600).await?;
            print!("{}", o.stdout);
            eprint!("{}", o.stderr);
            std::process::exit(o.code);
        }
        Cmd::Logcat { device, filter } => {
            let id = ready(&device).await?;
            let mut rx = nx.bus.subscribe();
            nx.follow_log(&id, &filter.join(" "))?;
            while let Ok(e) = rx.recv().await {
                match e {
                    Event::Log { lines, .. } => println!("{}", lines.join("\n")),
                    Event::LogClosed { .. } => break,
                    _ => {}
                }
            }
        }
        Cmd::Snapshot(s) => {
            let (Snap::List { device } | Snap::Save { device, .. } | Snap::Load { device, .. } | Snap::Delete { device, .. }) = &s;
            let id = nx.resolve(device)?.id;
            nx.attach(&id).await?;
            if let Snap::List { .. } = s {
                return show(json, &nx.snapshots(&id).await?, |v| v.iter().map(|s| format!("{}  {} MB", s.id, s.size >> 20)).collect::<Vec<_>>().join("\n"));
            }
            let c = nx.control(&ready(device).await?).await?;
            match &s {
                Snap::Save { name, .. } => c.save_snapshot(name).await?,
                Snap::Load { name, .. } => nx.load_snapshot(&id, name).await?,
                Snap::Delete { name, .. } => c.delete_snapshot(name).await?,
                Snap::List { .. } => unreachable!(),
            }
        }
        Cmd::Network { device, profile } => nx.set_network(&ready(&device).await?, &profile).await?,
        Cmd::Test { workflow, device } => {
            let wf: automation::Workflow = serde_json::from_str(&std::fs::read_to_string(workflow)?)?;
            wf.validate()?;
            let mut ok = true;
            let mut reports = vec![];
            for d in &device {
                let d = nx.resolve(d)?;
                nx.attach(&d.id).await?;
                if nx.serial(&d.id).is_ok() {
                    nx.wait_booted(&d.id, Duration::from_secs(1200)).await?;
                }
                let r = automation::run(&nx, &wf, &d.id).await?;
                ok &= r.passed;
                reports.push(r);
            }
            show(json, &reports, |v| {
                v.iter()
                    .map(|r| format!("{} on {} (Android {}): {}", if r.passed { "PASSED" } else { "FAILED" }, r.device_name, r.android, r.dir.join("report.html").display()))
                    .collect::<Vec<_>>()
                    .join("\n")
            })?;
            if !ok {
                std::process::exit(1);
            }
        }
        Cmd::Supervise { device } => {
            nx.attach(&device).await?;
            nx.wait_booted(&device, Duration::from_secs(1800)).await?;
        }
        Cmd::Audit { limit } => show(json, &nx.store.audit_log(limit)?, |v| {
            v.iter().map(|e| format!("{} {:<9} {:<18} {:<7} {} {}", e.at, e.actor, e.action, e.outcome, e.target, e.detail)).collect::<Vec<_>>().join("\n")
        })?,
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn command_tree_is_consistent() {
        <super::Cli as clap::CommandFactory>::command().debug_assert();
    }
}
