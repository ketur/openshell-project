//! Host setup: gateway drop-in, image build, diagnostics.

use crate::openshell::{Openshell, render, s};
use crate::{assets, gpu, secrets, state};
use anyhow::{Context, Result, bail};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub fn id_of(flag: &str) -> Option<u32> {
    let o = Command::new("id").arg(flag).output().ok()?;
    String::from_utf8_lossy(&o.stdout).trim().parse().ok()
}

pub fn engine_for(driver: &str) -> &'static str {
    if driver == "podman" { "podman" } else { "docker" }
}

/// The container engine behind the gateway: where osbx builds, inspects and
/// pulls images.
pub fn engine() -> &'static str {
    engine_for(&crate::settings::get_str("sandbox.driver"))
}

pub fn is_podman() -> bool {
    engine() == "podman"
}

/// `sandbox.driver` when it is not set: Podman if it is the only engine here.
pub fn default_driver() -> &'static str {
    static DRIVER: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    DRIVER.get_or_init(|| {
        let version = |bin: &str| {
            let o = Command::new(bin).arg("--version").output().ok()?;
            o.status.success().then(|| String::from_utf8_lossy(&o.stdout).to_lowercase())
        };
        match version("docker") {
            // podman-docker installs a `docker` command that is Podman.
            Some(v) if v.contains("podman") => "podman",
            Some(_) => "docker",
            None if version("podman").is_some() => "podman",
            None => "docker",
        }
    })
}

/// The reference to pull `image` by. Podman resolves short names through its
/// own alias list (`hello-world` is quay.io/podman/hello), so spell them out.
pub fn pull_ref(image: &str) -> String {
    if is_podman() { crate::kits::normalize_oci(image) } else { image.to_string() }
}

/// The reference to hand to the gateway: Podman finds local images by their
/// short name, but does not pull by one.
pub fn sandbox_image_ref(image: &str) -> String {
    if !is_podman() || image_exists("podman", image) {
        return image.to_string();
    }
    if image == "osbx/gpu-agent:latest" {
        eprintln!("osbx: the agent image is not built yet: osbx image build");
        return image.to_string();
    }
    pull_ref(image)
}

/// For features only BuildKit has.
pub fn require_buildx(what: &str) -> Result<()> {
    if is_podman() {
        bail!("{what} needs Docker Buildx, which Podman does not have");
    }
    Ok(())
}

pub struct ImageBuild<'a> {
    pub tag: &'a str,
    pub engine: &'a str,
    pub uid: Option<u32>,
    pub gid: Option<u32>,
    pub cuda_image: Option<&'a str>,
    pub no_cache: bool,
    pub pull: bool,
    /// mise config files layered into /etc/mise/conf.d (see `image_mise_configs`).
    pub mise_configs: Vec<PathBuf>,
}

/// Where `osbx image build` picks up mise config files without `--mise-config`.
pub fn image_mise_dir() -> PathBuf {
    state::config_dir().join("image/mise")
}

/// The image's extra mise configs: `*.toml` in `image_mise_dir()` (sorted),
/// then the `--mise-config` files in the order given.
pub fn image_mise_configs(extra: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut v: Vec<PathBuf> = match std::fs::read_dir(image_mise_dir()) {
        Ok(rd) => rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_file() && p.extension().is_some_and(|x| x == "toml")).collect(),
        Err(_) => vec![],
    };
    v.sort();
    for p in extra {
        if !p.is_file() {
            bail!("--mise-config {}: no such file", p.display());
        }
        v.push(p.clone());
    }
    Ok(v)
}

const MISE_MARKER: &str = "# osbx:mise-conf.d\n";
const HEREDOC_END: &str = "OSBX_MISE_CONFIG_EOF";

/// The embedded Dockerfile with each mise config copied to
/// /etc/mise/conf.d/NN-<name>.toml before the image is provisioned. The
/// heredocs are quoted, so Docker copies the files verbatim. A file that is
/// not valid TOML is an error here: mise would only warn and skip it.
pub fn render_dockerfile(configs: &[(String, String)]) -> Result<String> {
    let mut copies = String::new();
    for (i, (name, body)) in configs.iter().enumerate() {
        toml::from_str::<toml::Table>(body).map_err(|e| anyhow::anyhow!("mise config {name} is not valid TOML: {e}"))?;
        if body.lines().any(|l| l.trim() == HEREDOC_END) {
            bail!("mise config {name} contains the line {HEREDOC_END}");
        }
        let stem: String = Path::new(name)
            .file_stem()
            .map(|s| s.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect())
            .unwrap_or_else(|| "config".into());
        let nl = if body.ends_with('\n') { "" } else { "\n" };
        copies.push_str(&format!(
            "# {name}\nCOPY <<'{HEREDOC_END}' /etc/mise/conf.d/{:02}-{stem}.toml\n{body}{nl}{HEREDOC_END}\n\n",
            50 + i
        ));
    }
    let df = assets::DOCKERFILE;
    if !df.contains(MISE_MARKER) {
        bail!("the embedded Dockerfile has no {:?} marker", MISE_MARKER.trim());
    }
    Ok(df.replacen(MISE_MARKER, &copies, 1))
}

pub fn image_build_args(b: &ImageBuild) -> Vec<String> {
    // Root cannot be the workload identity; fall back to 1000.
    let uid = b.uid.filter(|u| *u != 0).unwrap_or(1000);
    let gid = b.gid.filter(|g| *g != 0).unwrap_or(1000);
    let mut a = s(&["build", "-t", b.tag]);
    a.extend(["--build-arg".into(), format!("UID={uid}")]);
    a.extend(["--build-arg".into(), format!("GID={gid}")]);
    if let Some(c) = b.cuda_image {
        let c = if b.engine == "podman" { crate::kits::normalize_oci(c) } else { c.to_string() };
        a.extend(["--build-arg".into(), format!("CUDA_IMAGE={c}")]);
    }
    if b.no_cache {
        a.push("--no-cache".into());
    }
    if b.pull {
        a.push("--pull".into());
    }
    a.push("-".into());
    a
}

/// Build the embedded Dockerfile, fed on stdin (no build context needed).
pub fn image_build(b: &ImageBuild, dry_run: bool) -> Result<()> {
    let args = image_build_args(b);
    let mut configs = vec![];
    for p in &b.mise_configs {
        let body = std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
        configs.push((p.display().to_string(), body));
    }
    let dockerfile = render_dockerfile(&configs)?;
    eprintln!("+ {} < <embedded Dockerfile>", render(b.engine, &args));
    for p in &b.mise_configs {
        eprintln!("  with mise config {}", p.display());
    }
    if dry_run {
        return Ok(());
    }
    let mut child = Command::new(b.engine)
        .args(&args)
        .stdin(Stdio::piped())
        .spawn()
        .with_context(|| format!("running {}", b.engine))?;
    child.stdin.take().unwrap().write_all(dockerfile.as_bytes())?;
    let status = child.wait()?;
    if !status.success() {
        bail!("{} build failed ({status})", b.engine);
    }
    Ok(())
}

pub fn image_exists(engine: &str, image: &str) -> bool {
    Command::new(engine)
        .args(["image", "inspect", image])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub fn write_gateway_dropin(dir: &Path, bind_mounts: bool, dry_run: bool) -> Result<PathBuf> {
    let path = dir.join(state::DROPIN_NAME);
    let body = assets::gateway_dropin(engine(), bind_mounts);
    if dry_run {
        eprintln!("would write {}:\n{body}", path.display());
        return Ok(path);
    }
    assets::materialize(dir, state::DROPIN_NAME, &body)?;
    eprintln!("osbx: wrote {}", path.display());
    Ok(path)
}

/// The first OpenShell release whose gateway reads `gateway.d`.
const DROPIN_OPENSHELL: (u32, u32, u32) = (0, 1, 12);

/// `openshell 0.1.12` -> (0, 1, 12)
fn parse_version(text: &str) -> Option<(u32, u32, u32)> {
    let v = text.split_whitespace().find(|w| w.starts_with(|c: char| c.is_ascii_digit()))?;
    let mut n = v.split(['.', '-', '+']).map(|p| p.parse::<u32>().ok());
    Some((n.next()??, n.next()??, n.next()??))
}

/// Older gateways ignore the drop-in without a word.
pub fn check_dropin_support(os: &Openshell) -> Result<()> {
    let Ok(text) = os.stdout(&s(&["--version"])) else { return Ok(()) };
    match parse_version(&text) {
        Some(v) if v < DROPIN_OPENSHELL => bail!(
            "{} does not read the gateway settings osbx writes; update OpenShell to 0.1.12 or newer",
            text.trim()
        ),
        _ => Ok(()),
    }
}

/// Wait until the restarted gateway answers.
pub fn wait_for_gateway(os: &Openshell) -> Result<()> {
    if os.dry_run {
        return Ok(());
    }
    for _ in 0..60 {
        if os.probe_ok(&s(&["status"])) {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    bail!("the gateway does not answer; see: journalctl --user -u openshell-gateway")
}

pub fn restart_gateway(dry_run: bool) -> Result<()> {
    let args = ["--user", "restart", "openshell-gateway"];
    eprintln!("+ systemctl {}", args.join(" "));
    if dry_run {
        return Ok(());
    }
    let st = Command::new("systemctl").args(args).status().context("running systemctl")?;
    if !st.success() {
        bail!(
            "could not restart the gateway; restart it yourself (snap: \
             `systemctl --user restart snap.openshell.user-gateway`)"
        );
    }
    Ok(())
}

// ---------------------------------------------------------------- diagnose

#[derive(Debug, Clone, serde::Serialize)]
pub struct Check {
    pub group: String,
    pub status: String,
    pub message: String,
    pub fix: String,
}

pub fn doctor_checks(os: &Openshell, image: &str, driver: &str) -> Vec<Check> {
    let mut v: Vec<Check> = vec![];
    let mut add = |group: &str, status: &str, message: String, fix: &str| {
        v.push(Check { group: group.into(), status: status.into(), message, fix: fix.into() });
    };
    let engine = engine_for(driver);

    match os.capture(&s(&["--version"])) {
        Ok(o) if o.status.success() => add("OpenShell", "ok", String::from_utf8_lossy(&o.stdout).trim().into(), ""),
        _ => add(
            "OpenShell",
            "fail",
            format!("`{}` not found", os.bin),
            "curl -LsSf https://raw.githubusercontent.com/NVIDIA/OpenShell/main/install.sh | sh",
        ),
    }
    let crate::gateway::Status { reachable, socket, .. } = crate::gateway::status(os);
    if reachable {
        add("OpenShell", "ok", "gateway (daemon) reachable".into(), "");
    } else {
        let fix = if engine == "podman" { "systemctl --user restart openshell-gateway" } else { "osbx daemon start" };
        add("OpenShell", "fail", "no reachable gateway".into(), fix);
    }
    if let Some((message, fix)) = socket.failure() {
        add("OpenShell", "fail", message.into(), fix);
    } else if socket == crate::gateway::DockerSocket::Current {
        add("OpenShell", "ok", "gateway Docker socket mount is current".into(), "");
    } else if reachable && socket == crate::gateway::DockerSocket::Unknown {
        add("OpenShell", "warn", "cannot verify the gateway Docker socket mount".into(), "osbx daemon logs");
    }
    let container_cfg = crate::gateway::config_path();
    let dropin = state::gateway_dropin_dir().join(state::DROPIN_NAME);
    let mounts = if state::bind_mounts_enabled() { "live workspace mounts" } else { "workspaces are copied" };
    if container_cfg.exists() {
        add("OpenShell", "ok", format!("osbx gateway config {} ({mounts})", container_cfg.display()), "");
    } else if dropin.exists() {
        add("OpenShell", "ok", format!("{} ({mounts})", dropin.display()), "");
    } else {
        add(
            "OpenShell",
            "warn",
            "no osbx gateway configuration: pinned GPUs, live mounts and workspace persistence are unavailable".into(),
            if engine == "podman" { "osbx setup" } else { "osbx daemon start   (package installs: osbx setup --package-gateway)" },
        );
    }

    // Podman always has CDI, and no such field.
    let format = if engine == "docker" { "{{json .CDISpecDirs}}" } else { "{{.Host.Arch}}" };
    let info = Command::new(engine).args(["info", "--format", format]).output();
    match info {
        Ok(o) if o.status.success() => {
            let dirs = String::from_utf8_lossy(&o.stdout).trim().to_string();
            add("Container engine", "ok", if engine == "docker" { "docker daemon reachable" } else { "podman works" }.into(), "");
            if engine == "docker" {
                if dirs.is_empty() || dirs == "null" || dirs == "[]" {
                    add(
                        "Container engine",
                        "fail",
                        "Docker CDI is disabled".into(),
                        "add {\"features\":{\"cdi\":true}} to /etc/docker/daemon.json, restart docker, then `osbx daemon restart`",
                    );
                } else {
                    add("Container engine", "ok", format!("Docker CDI enabled, spec dirs {dirs}"), "");
                }
            }
        }
        _ => add("Container engine", "fail", if engine == "docker" { "docker daemon not reachable" } else { "podman does not work" }.into(), &format!("check `{engine} info`")),
    }
    if image_exists(engine, image) {
        add("Container engine", "ok", format!("image {image} present"), "");
    } else {
        add("Container engine", "warn", format!("image {image} not built"), "osbx image build");
    }

    // Nothing to complain about when sandboxes do not ask for a GPU.
    let wanted = crate::settings::get_str("sandbox.gpus") != "none";
    match gpu::host_gpus() {
        _ if !wanted => add("GPU", "ok", "off (sandbox.gpus is none)".into(), ""),
        Some(g) if !g.is_empty() => {
            for x in &g {
                add("GPU", "ok", format!("GPU {}: {} {}", x.index, x.name, x.uuid), "");
            }
        }
        _ => match gpu::device_node_count() {
            0 => add(
                "GPU",
                "fail",
                "no NVIDIA GPU or driver found on this host".into(),
                "install the NVIDIA driver (ignore if the gateway is remote, or use --gpus none)",
            ),
            n => add("GPU", "warn", format!("{n} /dev/nvidia* device(s), nvidia-smi not on PATH"), "add nvidia-smi to PATH"),
        },
    }
    let specs = if wanted { gpu::cdi_specs() } else { vec![] };
    if wanted && specs.is_empty() {
        add(
            "GPU",
            "fail",
            "no nvidia.com/gpu CDI spec in /etc/cdi or /var/run/cdi".into(),
            "sudo nvidia-ctk cdi generate --output=/etc/cdi/nvidia.yaml (NixOS: hardware.nvidia-container-toolkit.enable = true)",
        );
    } else {
        for sp in specs {
            add("GPU", "ok", format!("CDI {}: {}", sp.path.display(), sp.devices.join(", ")), "");
        }
    }

    if reachable {
        let stored = secrets::stored(os);
        if stored.is_empty() {
            add("Secrets", "warn", "no stored secrets; agents must sign in inside the sandbox".into(), "osbx secret set anthropic   (or: osbx secret import)");
        } else {
            for sec in stored {
                add("Secrets", "ok", format!("{} ({})", sec.service, sec.sandbox.unwrap_or("global".into())), "");
            }
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(parse_version("openshell 0.1.12\n"), Some((0, 1, 12)));
        assert_eq!(parse_version("openshell 0.1.15-pre.2"), Some((0, 1, 15)));
        assert_eq!(parse_version("openshell"), None);
        assert!(parse_version("openshell 0.1.6").unwrap() < DROPIN_OPENSHELL);
    }

    #[test]
    fn build_args() {
        let a = image_build_args(&ImageBuild {
            tag: "t:1",
            engine: "docker",
            uid: Some(0),
            gid: Some(100),
            cuda_image: Some("nvidia/cuda:12.6.3-runtime-ubuntu24.04"),
            no_cache: true,
            pull: false,
            mise_configs: vec![],
        });
        assert_eq!(
            a.join(" "),
            "build -t t:1 --build-arg UID=1000 --build-arg GID=100 \
             --build-arg CUDA_IMAGE=nvidia/cuda:12.6.3-runtime-ubuntu24.04 --no-cache -"
        );
    }

    #[test]
    fn mise_configs_are_copied_before_provisioning() {
        let plain = render_dockerfile(&[]).unwrap();
        assert!(!plain.contains("osbx:mise-conf.d") && !plain.contains("COPY <<'OSBX_MISE_CONFIG_EOF'"));
        let df = render_dockerfile(&[
            ("/h/ml.toml".into(), "[tools]\npython = \"3.12\"\n".into()),
            ("/h/my pkgs.toml".into(), "[bootstrap.packages]\n\"apt:tree\" = \"latest\"".into()),
        ])
        .unwrap();
        let a = df
            .find("COPY <<'OSBX_MISE_CONFIG_EOF' /etc/mise/conf.d/50-ml.toml\n[tools]\npython = \"3.12\"\nOSBX_MISE_CONFIG_EOF\n")
            .unwrap();
        let b = df
            .find("/etc/mise/conf.d/51-my-pkgs.toml\n[bootstrap.packages]\n\"apt:tree\" = \"latest\"\nOSBX_MISE_CONFIG_EOF\n")
            .unwrap();
        let provision = df.find("mise bootstrap --yes --skip tools").unwrap();
        assert!(df.find("COPY <<'EOF' /etc/mise/config.toml").unwrap() < a && a < b && b < provision);
        let bad = render_dockerfile(&[("bad.toml".into(), "[tools\n".into())]).unwrap_err();
        assert!(bad.to_string().contains("bad.toml is not valid TOML"));
        let clash = "a = '''\nOSBX_MISE_CONFIG_EOF\n'''\n";
        assert!(render_dockerfile(&[("x.toml".into(), clash.into())]).is_err());
    }
}
