//! Files compiled into the binary so `osbx` needs nothing next to it.

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

pub const DOCKERFILE: &str = include_str!("../assets/Dockerfile");
/// Base sandbox policy: filesystem, Landlock and process settings. Network
/// rules are rendered from the osbx policy store.
pub const POLICY: &str = include_str!("../assets/policy.yaml");
pub const GATEWAY_BASE: &str = include_str!("../assets/gateway.toml");
pub const GATEWAY_PODMAN: &str = include_str!("../assets/gateway-podman.toml");
pub const GATEWAY_BIND_MOUNTS: &str = include_str!("../assets/gateway-bind-mounts.toml");

/// The gateway drop-in for a compute driver (`docker` or `podman`).
pub fn gateway_dropin(driver: &str, bind_mounts: bool) -> String {
    let podman = driver == "podman";
    let mut t = if podman { GATEWAY_PODMAN } else { GATEWAY_BASE }.to_string();
    if bind_mounts {
        t.push_str(&if podman { GATEWAY_BIND_MOUNTS.replace("drivers.docker", "drivers.podman") } else { GATEWAY_BIND_MOUNTS.to_string() });
    }
    t
}

/// Write `contents` to `dir/name` if it differs, returning the path.
pub fn materialize(dir: &Path, name: &str, contents: &str) -> Result<PathBuf> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let path = dir.join(name);
    if std::fs::read_to_string(&path).ok().as_deref() != Some(contents) {
        std::fs::write(&path, contents).with_context(|| format!("writing {}", path.display()))?;
    }
    Ok(path)
}

pub fn get(name: &str) -> Option<&'static str> {
    match name {
        "dockerfile" => Some(DOCKERFILE),
        "policy" => Some(POLICY),
        "gateway" => Some(GATEWAY_BASE),
        "gateway-podman" => Some(GATEWAY_PODMAN),
        "gateway-bind-mounts" => Some(GATEWAY_BIND_MOUNTS),
        _ => None,
    }
}

pub fn names() -> Vec<String> {
    ["dockerfile", "policy", "gateway", "gateway-podman", "gateway-bind-mounts"].iter().map(|s| s.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropins_configure_only_their_driver() {
        for (driver, other) in [("docker", "podman"), ("podman", "docker")] {
            for mounts in [false, true] {
                let v: toml::Value = toml::from_str(&gateway_dropin(driver, mounts)).unwrap();
                let drivers = v["openshell"]["drivers"].as_table().unwrap();
                assert!(!drivers.contains_key(other));
                let d = &drivers[driver];
                assert_eq!(d["allow_driver_config"].as_bool(), Some(true));
                assert_eq!(d.get("enable_bind_mounts").and_then(|x| x.as_bool()), mounts.then_some(true));
                assert_eq!(d.get("resource_admission").is_some(), mounts);
            }
        }
        // The Podman driver rejects unknown keys, and this one is Docker's.
        assert!(!gateway_dropin("podman", true).contains("persist_workspace"));
    }
}
