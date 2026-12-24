//! sbx `template`: sandbox snapshots as images in the local Docker or Podman store.

use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::process::{Command, Stdio};

pub const LABEL: &str = "osbx.template";

/// Values that stop OpenShell from taking a container for one of its sandboxes.
pub const OPENSHELL_LABELS: [&str; 3] = ["openshell.managed=false", "openshell.ai/sandbox-id=\"\"", "openshell.ai/sandbox-name=\"\""];

pub fn docker(args: &[&str]) -> Result<String> {
    let o = Command::new(crate::setup::engine()).args(args).stdin(Stdio::null()).output().with_context(|| format!("running {}", crate::setup::engine()))?;
    if !o.status.success() {
        bail!("{} {} failed: {}", crate::setup::engine(), args.join(" "), String::from_utf8_lossy(&o.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}

pub fn docker_status(args: &[&str], dry_run: bool) -> Result<()> {
    eprintln!("+ {} {}", crate::setup::engine(), args.join(" "));
    if dry_run {
        return Ok(());
    }
    let st = Command::new(crate::setup::engine()).args(args).status().with_context(|| format!("running {}", crate::setup::engine()))?;
    if !st.success() {
        bail!("{} {} failed", crate::setup::engine(), args.first().copied().unwrap_or_default());
    }
    Ok(())
}

/// The workload container (not the supervisor) that backs OpenShell
/// sandbox `id`.
pub fn container_of(id: &str) -> Result<String> {
    let out = docker(&[
        "ps", "-a", "--no-trunc", "--filter", &format!("label=openshell.ai/sandbox-name={id}"),
        "--format", "{{.ID}}\t{{.Label \"openshell.ai/isolation-role\"}}",
    ])?;
    out.lines()
        .filter_map(|l| l.split_once('\t'))
        .find(|(_, role)| *role != "supervisor")
        .map(|(cid, _)| cid.to_string())
        .with_context(|| format!("no workload container for sandbox {id} in {} (does the setting sandbox.driver match the gateway?)", crate::setup::engine()))
}

/// The volume (or bind source) mounted at `dest` in container `cid`.
pub fn mount_source(cid: &str, dest: &str) -> Option<(String, String)> {
    let v: Value = serde_json::from_str(&docker(&["inspect", "--format", "{{json .Mounts}}", cid]).ok()?).ok()?;
    v.as_array()?.iter().find(|m| m["Destination"] == dest).map(|m| {
        let kind = m["Type"].as_str().unwrap_or("").to_string();
        let src = if kind == "volume" { m["Name"].as_str() } else { m["Source"].as_str() };
        (kind, src.unwrap_or("").to_string())
    })
}

/// The image's `ENV` (OpenShell does not apply it to sandbox processes).
pub fn image_env(image: &str) -> Vec<(String, String)> {
    docker(&["image", "inspect", "--format", "{{json .Config.Env}}", image])
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<String>>(t.trim()).ok())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|e| e.split_once('=').map(|(k, v)| (k.to_string(), v.to_string())))
        // The last two are about the container a snapshot was taken from.
        .filter(|(k, _)| !matches!(k.as_str(), "HOME" | "HOSTNAME" | "container"))
        .collect()
}

/// User and working directory of an image, for a clean committed config.
pub fn image_config(image: &str) -> (String, String) {
    let v: Value = docker(&["image", "inspect", image])
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null);
    let cfg = &v[0]["Config"];
    (
        cfg["User"].as_str().unwrap_or("").to_string(),
        cfg["WorkingDir"].as_str().unwrap_or("/sandbox").to_string(),
    )
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Image {
    pub repository: String,
    pub tag: String,
    pub id: String,
    pub digest: String,
    pub created: String,
    pub size: String,
}

impl Image {
    pub fn reference(&self) -> String {
        if self.repository == "<none>" { self.id.clone() } else { format!("{}:{}", self.repository, self.tag) }
    }
}

pub fn images(filters: &[&str]) -> Result<Vec<Image>> {
    // Field by field: `{{json .}}` has other names and types in Podman.
    const FIELDS: &str = "{{.Repository}}\t{{.Tag}}\t{{.ID}}\t{{.Digest}}\t{{.CreatedAt}}\t{{.Size}}";
    let mut args = vec!["images", "--no-trunc", "--digests", "--format", FIELDS];
    for f in filters {
        args.extend(["--filter", f]);
    }
    Ok(docker(&args)?.lines().filter_map(parse_image).collect())
}

fn parse_image(line: &str) -> Option<Image> {
    let f: Vec<&str> = line.split('\t').collect();
    let [repository, tag, id, digest, created, size] = f[..] else { return None };
    Some(Image {
        repository: repository.into(),
        tag: tag.into(),
        id: id.into(),
        digest: digest.into(),
        created: created.into(),
        size: size.into(),
    })
}

/// Unix seconds an image was created.
pub fn created_secs(id: &str) -> Option<u64> {
    let t = docker(&["image", "inspect", "--format", "{{.Created}}", id]).ok()?;
    crate::out::parse_until(t.trim().get(..19)?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_lines() {
        let i = parse_image("localhost/osbx/gpu-agent\tlatest\tsha256:ab\tsha256:cd\t2026-12-24 01:17:24 +0000 UTC\t1.04 GB").unwrap();
        assert_eq!((i.reference().as_str(), i.size.as_str()), ("localhost/osbx/gpu-agent:latest", "1.04 GB"));
        assert_eq!(parse_image("<none>\t<none>\tsha256:ab\t<none>\tx\t1B").unwrap().reference(), "sha256:ab");
        assert!(parse_image("").is_none());
    }
}
