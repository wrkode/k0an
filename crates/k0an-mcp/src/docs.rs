//! search_docs: the product documentation baked into the image
//! (`/opt/k0an/docs`, bundles made from docs-sources.yaml), searched offline.

use std::collections::HashMap;
use std::path::PathBuf;

use k0an_docs::{Hit, Index};
use serde_json::Value;
use tokio::sync::OnceCell;

use crate::kube_access::Target;
use crate::status::str_at;

/// How many passages one search returns: enough to answer from, few enough to read.
pub const MAX_HITS: usize = 5;

static INDEX: OnceCell<Result<Index, String>> = OnceCell::const_new();

pub fn dir() -> PathBuf {
    std::env::var_os("K0AN_DOCS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/opt/k0an/docs"))
}

/// The index, read on first use (a few MB of gzipped JSON) and kept.
pub async fn index() -> Result<&'static Index, String> {
    INDEX
        .get_or_init(|| async {
            let d = dir();
            tokio::task::spawn_blocking(move || {
                let bundles = k0an_docs::read_dir(&d).map_err(|e| {
                    format!("no documentation is installed ({e:#}). Answer from the skills and the cluster, and say the docs could not be searched.")
                })?;
                if bundles.is_empty() {
                    return Err(format!("no documentation bundles in {}", d.display()));
                }
                Ok(Index::new(bundles))
            })
            .await
            .unwrap_or_else(|e| Err(format!("loading the documentation failed: {e}")))
        })
        .await
        .as_ref()
        .map_err(Clone::clone)
}

/// The version this installation runs of each product whose docs may be
/// installed, where k0an can see it. It decides which version of a product's
/// docs a search reads when several are installed.
pub async fn installed_versions(t: &Target) -> HashMap<String, String> {
    let mut out = HashMap::new();
    if let Ok(Some(mgmt)) = crate::checks::get_value(t, "Management", None, "kcm").await {
        let release = str_at(&mgmt, "/spec/release").to_string();
        if let Ok(Some(rel)) = crate::checks::get_value(t, "Release", None, &release).await {
            let v = str_at(&rel, "/spec/version");
            if !v.is_empty() {
                out.insert("k0rdent".to_string(), v.to_string());
            }
        }
    }
    if let Ok(Some(nodes)) = crate::checks::list_values(t, "Node", None).await
        && let Some(node) = nodes.first()
    {
        let kubelet = str_at(node, "/status/nodeInfo/kubeletVersion");
        if let Some((v, _)) = kubelet.split_once("+k0s") {
            out.insert("k0s".to_string(), v.trim_start_matches('v').to_string());
        }
    }
    // MKE 4: the version the MKE docs give ("Obtain the version of the current
    // MKE 4 cluster"): `kubectl -n mke get mkeconfig mke -o jsonpath='{.spec.version}'`.
    if let Ok(Some(cfg)) = crate::checks::get_value(t, "MkeConfig", Some("mke"), "mke").await
        && let Some(v) = semver(str_at(&cfg, "/spec/version"))
    {
        out.insert("mke".to_string(), v);
    }
    // Sveltos: the addon-controller's image tag (k0rdent installs it in
    // projectsveltos; standalone installs use the same namespace).
    if let Ok(Some(dep)) =
        crate::checks::get_value(t, "Deployment", Some("projectsveltos"), "addon-controller").await
        && let Some(v) = image_version(&dep, "addon-controller")
    {
        out.insert("sveltos".to_string(), v);
    }
    out
}

/// "v4.1.2", "4.1.2-rc.1" → "4.1.2"; None when it is not a version.
fn semver(s: &str) -> Option<String> {
    let s = s.trim().trim_start_matches('v');
    let core: String = s
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let core = core.trim_end_matches('.');
    (core.split('.').count() >= 2 && core.split('.').all(|p| !p.is_empty()))
        .then(|| core.to_string())
}

/// The version in the tag of the first container whose image name contains `name`.
fn image_version(dep: &Value, name: &str) -> Option<String> {
    dep.pointer("/spec/template/spec/containers")?
        .as_array()?
        .iter()
        .filter_map(|c| c.get("image")?.as_str())
        .filter(|img| img.contains(name))
        .find_map(|img| {
            let img = img.split('@').next()?;
            let (_, tag) = img.rsplit_once(':')?;
            if tag.contains('/') { None } else { semver(tag) }
        })
}

/// One hit as the model reads it.
pub fn render(hits: &[Hit]) -> String {
    hits.iter()
        .enumerate()
        .map(|(i, h)| {
            let place = if h.passage.section.is_empty() {
                h.passage.title.clone()
            } else {
                format!("{} › {}", h.passage.title, h.passage.section)
            };
            format!(
                "[{}] {} {} — {}\n{}\n{}",
                i + 1,
                h.product,
                h.version,
                place,
                h.passage.url,
                readable(&h.passage.text)
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Some pages (generated API references) hold HTML tables; read as text they
/// are a third the size. The bundle keeps them as published.
fn readable(text: &str) -> String {
    if text.contains("</td>") || text.contains("<br/>") {
        k0an_docs::build::plain_text(text)
    } else {
        text.to_string()
    }
}

pub fn products_line(index: &Index) -> String {
    index
        .products()
        .iter()
        .map(|p| format!("{} {}", p.name, p.version))
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn versions_from_strings_and_images() {
        assert_eq!(semver("v4.1.2"), Some("4.1.2".into()));
        assert_eq!(semver("1.19.0-rc.1"), Some("1.19.0".into()));
        assert_eq!(semver("latest"), None);
        assert_eq!(semver(""), None);
        let dep = json!({"spec":{"template":{"spec":{"containers":[
            {"image":"registry:5000/kube-rbac-proxy:v0.18"},
            {"image":"docker.io/projectsveltos/addon-controller:v1.18.0"}]}}}});
        assert_eq!(
            image_version(&dep, "addon-controller"),
            Some("1.18.0".into())
        );
        let digest = json!({"spec":{"template":{"spec":{"containers":[
            {"image":"localhost:5000/projectsveltos/addon-controller@sha256:abc"}]}}}});
        assert_eq!(image_version(&digest, "addon-controller"), None);
    }
}
