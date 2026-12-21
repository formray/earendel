//! Package pinned classic scripts when a page leaves the source workspace.
//! The authored bytes, source hashes and editing limits always apply to the compact original.
use std::sync::OnceLock;

use base64::{engine::general_purpose::STANDARD, Engine};
use lol_html::{element, html_content::ContentType, HtmlRewriter, Settings};
use sha2::{Digest, Sha256, Sha384, Sha512};

use crate::WorkspaceError;

/// Shown while writing a page and when an actor looks for a bundled library on disk.
pub const DELIVERY_NOTE: &str = "Write classic script references relative to the page. These bundled files may be absent from the source tree: check_web resolves them offline, finish materializes them for writable projects, and the standalone HTML download embeds the scripts.";
pub const AUTHOR_NOTE: &str = r#"For new Three.js pages use one bundled r187 script: <script src="vendor/three-r187/three.min.js"></script> (WebGL 2) or vendor/three-r187/three.webgpu.min.js (THREE.WebGPURenderer, await renderer.init(), THREE.TSL). Both expose THREE.OrbitControls. Adjust relative paths from nested pages. Keep vendor/three-r128/three.min.js only for legacy pages."#;

/// Existing pages retain their exact r128 bytes, separate controls and integrity checks.
pub const LIBRARY_DIR: &str = "vendor/three-r128";
const LICENSE: &str = include_str!("../assets/three-r128/LICENSE");
const THREE: &[u8] = include_bytes!("../assets/three-r128/three.min.js");
const CONTROLS: &[u8] = include_bytes!("../assets/three-r128/OrbitControls.js");

const CURRENT_DIR: &str = "vendor/three-r187";
const CURRENT_LICENSE: &str = include_str!("../assets/three-r187/LICENSE");
const WEBGL: &[u8] = include_bytes!("../assets/three-r187/three.min.js");
const WEBGPU: &[u8] = include_bytes!("../assets/three-r187/three.webgpu.min.js");

struct Script {
    url: String,
    integrity: [String; 3],
}

impl Script {
    fn new(bytes: &[u8]) -> Self {
        Self {
            url: format!("data:text/javascript;base64,{}", STANDARD.encode(bytes)),
            integrity: [
                format!("sha256-{}", STANDARD.encode(Sha256::digest(bytes))),
                format!("sha384-{}", STANDARD.encode(Sha384::digest(bytes))),
                format!("sha512-{}", STANDARD.encode(Sha512::digest(bytes))),
            ],
        }
    }

    /// Match the full project path. Both revisions use the filename three.min.js.
    fn lookup(url: &str, path: &str) -> Option<(&'static Self, &'static str)> {
        let local = resolve(path, url).and_then(|p| library(&p));
        let (dir, name) = local.or_else(|| pinned_file(url).map(|name| (LIBRARY_DIR, name)))?;
        static GL: OnceLock<Script> = OnceLock::new();
        static GPU: OnceLock<Script> = OnceLock::new();
        match (dir, name) {
            (CURRENT_DIR, "three.min.js") => Some((GL.get_or_init(|| Self::new(WEBGL)), CURRENT_LICENSE)),
            (CURRENT_DIR, "three.webgpu.min.js") => Some((GPU.get_or_init(|| Self::new(WEBGPU)), CURRENT_LICENSE)),
            (LIBRARY_DIR, name) => Self::legacy(name).map(|s| (s, LICENSE)),
            _ => None,
        }
    }

    fn legacy(name: &str) -> Option<&'static Self> {
        static CORE: OnceLock<Script> = OnceLock::new();
        static ORBIT: OnceLock<Script> = OnceLock::new();
        match name {
            "three.min.js" => Some(CORE.get_or_init(|| Self::new(THREE))),
            "OrbitControls.js" => Some(ORBIT.get_or_init(|| Self::new(CONTROLS))),
            _ => None,
        }
    }

    fn matches_integrity(&self, value: &str) -> bool {
        // SRI selects the strongest recognized algorithm and accepts any matching digest at that strength.
        if value.trim().is_empty() {
            return true;
        }
        for expected in self.integrity.iter().rev() {
            let Some((algo, _)) = expected.split_once('-') else {
                continue;
            };
            if value
                .split_ascii_whitespace()
                .any(|item| item.split_once('-').is_some_and(|(a, _)| a == algo))
            {
                return value.split_ascii_whitespace().any(|item| item == expected);
            }
        }
        false
    }
}

/// The library file an Earendel or pinned CDN address names (the same library and version the
/// project's copy holds), if it names one.
fn pinned_file(url: &str) -> Option<&'static str> {
    match url.trim() {
        "earendel:three/r128/three.min.js"
        | "https://cdnjs.cloudflare.com/ajax/libs/three.js/r128/three.min.js"
        | "https://unpkg.com/three@0.128.0/build/three.min.js"
        | "https://cdn.jsdelivr.net/npm/three@0.128.0/build/three.min.js" => Some("three.min.js"),
        "earendel:three/r128/OrbitControls.js"
        | "https://unpkg.com/three@0.128.0/examples/js/controls/OrbitControls.js"
        | "https://cdn.jsdelivr.net/npm/three@0.128.0/examples/js/controls/OrbitControls.js" => Some("OrbitControls.js"),
        _ => None,
    }
}

/// A classic script element (no module, no other type), the only kind the pinned files serve.
fn classic(el: &lol_html::html_content::Element) -> bool {
    el.namespace_uri() == "http://www.w3.org/1999/xhtml"
        && matches!(el.get_attribute("type").unwrap_or_default().trim().to_ascii_lowercase().as_str(), "" | "text/javascript" | "application/javascript")
}

type LibraryFiles = [(&'static str, &'static [u8]); 3];

/// The legacy scripts and their MIT notice.
pub fn library_files() -> LibraryFiles {
    [("three.min.js", THREE), ("OrbitControls.js", CONTROLS), ("LICENSE", LICENSE.as_bytes())]
}

fn current_files() -> LibraryFiles {
    [("three.min.js", WEBGL), ("three.webgpu.min.js", WEBGPU), ("LICENSE", CURRENT_LICENSE.as_bytes())]
}

/// The same allowlist drives discovery, source exclusion, embedding and delivery.
fn releases() -> [(&'static str, LibraryFiles); 2] {
    [(CURRENT_DIR, current_files()), (LIBRARY_DIR, library_files())]
}

pub fn managed_paths() -> Vec<String> {
    releases().into_iter().flat_map(|(dir, files)| files.map(|(name, _)| format!("{dir}/{name}"))).collect()
}

fn library(path: &str) -> Option<(&'static str, &'static str)> {
    let (parent, file) = path.rsplit_once('/')?;
    releases().into_iter().find(|(dir, _)| *dir == parent)
        .and_then(|(dir, files)| files.into_iter().find(|(n, _)| *n == file).map(|(name, _)| (dir, name)))
}

type Dependencies = std::collections::BTreeSet<(&'static str, &'static str)>;

/// Whether the project path is one of the library files: held apart from the sources, as the host
/// places them and the model does not read or count them.
pub fn is_library_file(path: &str) -> bool {
    library(path).is_some()
}

/// The project path a relative `src` in the page at `page` names; None for an address with a
/// scheme, an absolute one, a query or fragment, or one that leaves the project.
fn resolve(page: &str, src: &str) -> Option<String> {
    let src = src.trim();
    if src.is_empty() || src.starts_with('/') || src.contains([':', '?', '#', '\\']) {
        return None;
    }
    let mut parts: Vec<&str> = page.split('/').collect();
    parts.pop();
    for piece in src.split('/') {
        match piece {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            piece => parts.push(piece),
        }
    }
    Some(parts.join("/"))
}

fn is_html(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("html") || ext.eq_ignore_ascii_case("htm"))
}

/// The page at `page` with each `earendel:three/r128/…` script address, and each CDN address of the
/// same pinned files ([`pinned_file`]), replaced by the relative path of the project's copy (None when
/// nothing changed), and the dependencies it uses. A CDN address is replaced only on a
/// classic script whose `integrity`, if any, matches the pinned bytes (as [`package`] inlines it); its
/// `integrity` and `crossorigin` go with it, since a page opened from disk loads its own file without
/// CORS, which those attributes would require.
fn localize(page: &str, source: &[u8]) -> (Option<Vec<u8>>, Dependencies) {
    if !is_html(page) || !source.windows(5).any(|s| s == b"three") {
        return (None, Dependencies::new());
    }
    let up = "../".repeat(page.matches('/').count());
    let (mut changed, mut uses) = (false, Dependencies::new());
    let mut output = Vec::new();
    let settings = Settings::new().append_element_content_handler(element!("script[src]", |el| {
        let src = el.get_attribute("src").unwrap_or_default();
        if let Some(name) = src.trim().strip_prefix("earendel:three/r128/") {
            if let Some(file) = library(&format!("{LIBRARY_DIR}/{name}")) {
                el.set_attribute("src", &format!("{up}{LIBRARY_DIR}/{name}"))?;
                changed = true;
                uses.insert(file);
            }
        } else if let Some(name) = pinned_file(&src).filter(|_| classic(el)) {
            let script = Script::legacy(name).expect("a pinned file has its script");
            if el.get_attribute("integrity").is_none_or(|v| script.matches_integrity(&v)) {
                el.set_attribute("src", &format!("{up}{LIBRARY_DIR}/{name}"))?;
                el.remove_attribute("integrity");
                el.remove_attribute("crossorigin");
                changed = true;
                uses.insert((LIBRARY_DIR, name));
            }
        } else if let Some(file) = resolve(page, &src).and_then(|p| library(&p)) {
            uses.insert(file);
        }
        Ok(())
    }));
    let mut rewriter = HtmlRewriter::new(settings, |chunk: &[u8]| output.extend_from_slice(chunk));
    if rewriter.write(source).and_then(|()| rewriter.end()).is_err() {
        return (None, Dependencies::new());
    }
    (changed.then_some(output), uses)
}

impl crate::workspace::Workspace {
    /// Before a delivery: every page's `earendel:three/…` address, and a pinned CDN address of the
    /// same files, becomes the relative path of the project's copy, and the library files are placed in their versioned directories, so
    /// the delivered page works when its file is opened in any browser. The paths it wrote.
    pub fn bring_libraries(&mut self) -> crate::workspace::Result<Vec<String>> {
        let mut written = Vec::new();
        let mut used = Dependencies::new();
        for row in self.sources()? {
            if !is_html(&row.path) {
                continue;
            }
            let source = self.source_bytes(&row.path)?;
            let (rewritten, uses) = localize(&row.path, &source);
            used.extend(uses);
            if let Some(text) = rewritten.and_then(|bytes| String::from_utf8(bytes).ok()) {
                self.write_file(&row.path, &text)?;
                written.push(row.path);
            }
        }
        for (dir, files) in releases() {
            if !used.iter().any(|(d, _)| *d == dir) {
                continue;
            }
            for (name, bytes) in files {
                // Keep the r128 pair together. The modern renderers are alternatives.
                if dir == CURRENT_DIR && name != "LICENSE" && !used.contains(&(dir, name)) {
                    continue;
                }
                let path = format!("{dir}/{name}");
                if self.bytes(&path, false, bytes.len() + 1).ok().as_deref() != Some(bytes) {
                    self.atomic(&path, bytes, false, 0o644)?;
                    written.push(path);
                }
            }
        }
        Ok(written)
    }
}

/// A bounded, standalone output, identical to the source if it has no supported dependencies.
pub fn package(path: &str, source: Vec<u8>, limit: usize) -> Result<Vec<u8>, WorkspaceError> {
    if source.len() > limit {
        return Err(WorkspaceError::FileTooLarge);
    }
    if !is_html(path) || !source.windows(5).any(|s| s == b"three") {
        return Ok(source);
    }
    let mut size = source.len();
    let mut notices = std::collections::BTreeSet::new();
    let mut over_limit = false;
    let mut output = Vec::new();
    let settings = Settings::new().append_element_content_handler(element!("script[src]", |el| {
        if !classic(el) {
            return Ok(());
        }
        let src = el.get_attribute("src").unwrap_or_default();
        let Some((script, notice)) = Script::lookup(&src, path) else {
            return Ok(());
        };
        if el
            .get_attribute("integrity")
            .is_some_and(|v| !script.matches_integrity(&v))
        {
            return Ok(());
        }
        size = size.saturating_add(script.url.len().saturating_sub(src.trim().len()));
        let first = notices.insert(notice);
        if first {
            size = size.saturating_add(notice.len() + 9);
        }
        if size > limit {
            over_limit = true;
            return Err("packaged HTML exceeds the delivery limit".into());
        }
        if first {
            el.before(&format!("<!-- {notice} -->"), ContentType::Html);
        }
        // A data URL retains the actual JS bytes (including for SRI), async/defer order,
        // nonce, and browser CSP enforcement. JS cannot escape into the enclosing markup.
        el.set_attribute("src", &script.url)?;
        Ok(())
    }));
    let mut sink_overflow = false;
    let mut rewriter = HtmlRewriter::new(settings, |chunk: &[u8]| {
        if output.len().saturating_add(chunk.len()) > limit {
            sink_overflow = true;
        } else if !sink_overflow {
            output.extend_from_slice(chunk);
        }
    });
    let result = rewriter.write(&source).and_then(|()| rewriter.end());
    if over_limit || sink_overflow {
        return Err(WorkspaceError::FileTooLarge);
    }
    if result.is_err() || notices.is_empty() {
        return Ok(source);
    }
    Ok(output)
}

/// The scripts, modules and stylesheets a page takes from another host (http, https or `//`),
/// after [`package`] has inlined the pinned ones: what an offline page cannot load. Scripts and
/// styles are read from their elements and from module imports and `@import` in their text.
pub fn internet_resources(html: &[u8]) -> Vec<String> {
    fn remote(url: &str) -> bool {
        let url = url.trim().to_ascii_lowercase();
        url.starts_with("http://") || url.starts_with("https://") || url.starts_with("//")
    }
    let found = std::cell::RefCell::new(Vec::<String>::new());
    let code = std::cell::RefCell::new(String::new());
    let push = |url: String| {
        let mut list = found.borrow_mut();
        if remote(&url) && !list.contains(&url) && list.len() < 20 {
            list.push(url.trim().to_owned());
        }
    };
    let settings = Settings::new()
        .append_element_content_handler(element!("script[src]", |el| {
            push(el.get_attribute("src").unwrap_or_default());
            Ok(())
        }))
        .append_element_content_handler(element!("link[href]", |el| {
            let rel = el.get_attribute("rel").unwrap_or_default().to_ascii_lowercase();
            if ["stylesheet", "modulepreload", "preload", "import"].iter().any(|r| rel.split_ascii_whitespace().any(|w| w == *r)) {
                push(el.get_attribute("href").unwrap_or_default());
            }
            Ok(())
        }))
        .append_element_content_handler(lol_html::text!("script, style", |chunk| {
            code.borrow_mut().push_str(chunk.as_str());
            if chunk.last_in_text_node() {
                code.borrow_mut().push('\n');
            }
            Ok(())
        }));
    let mut rewriter = HtmlRewriter::new(settings, |_: &[u8]| {});
    if rewriter.write(html).and_then(|()| rewriter.end()).is_err() {
        return found.into_inner();
    }
    // `import x from "…"`, `import "…"`, `import("…")`, `export … from "…"`, `@import url(…)`.
    let text = code.into_inner();
    for m in pycompat::pyre!(r#"(?:\bfrom|\bimport\s*\(?|@import(?:\s+url\()?)\s*['"]?((?:https?:)?//[^'"\s)]+)"#).finditer(&text) {
        if let Some(url) = m.group(1) {
            push(url.to_owned());
        }
    }
    found.into_inner()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_internet_resources_of_a_page_are_named_after_packaging() {
        let page = r#"<!doctype html><link rel=stylesheet href="https://cdn.example/a.css"><link rel=icon href="https://x/i.png">
            <script src="https://cdn.jsdelivr.net/npm/chart.js"></script><script src="local.js"></script>
            <script type=module>import * as d3 from 'https://cdn.jsdelivr.net/npm/d3@7/+esm'; import("//esm.sh/x"); const s = "https://example.com/not-loaded";</script>
            <style>@import url(https://fonts.example/f.css); body { color: red }</style>"#;
        assert_eq!(internet_resources(page.as_bytes()), [
            "https://cdn.example/a.css", "https://cdn.jsdelivr.net/npm/chart.js", "https://cdn.jsdelivr.net/npm/d3@7/+esm",
            "//esm.sh/x", "https://fonts.example/f.css"]);
        // The pinned Three.js is inlined first, so it is no longer an internet resource.
        let three = format!("<script src='{PIN}'></script>");
        assert!(internet_resources(&package("a.html", three.clone().into_bytes(), 2_000_000).unwrap()).is_empty());
        assert_eq!(internet_resources(three.as_bytes()), [PIN]);
        assert!(internet_resources(b"<p>offline</p><script>let a = 1</script>").is_empty());
    }

    const PIN: &str = "https://unpkg.com/three@0.128.0/build/three.min.js";

    #[test]
    fn modern_three_does_not_replace_modules_unknown_paths_or_mismatched_integrity() {
        let legacy = STANDARD.encode(Sha256::digest(THREE));
        for attrs in [
            "type=module src='vendor/three-r187/three.webgpu.min.js'".to_string(),
            "src='vendor/three-r187/OrbitControls.js'".to_string(),
            "src='https://unpkg.com/three@0.187.0/build/three.module.js'".to_string(),
            format!("integrity='sha256-{legacy}' src='vendor/three-r187/three.min.js'"),
        ] {
            let html = format!("<script {attrs}></script>");
            assert_eq!(package("index.html", html.as_bytes().to_vec(), 2_000_000).unwrap(), html.as_bytes());
        }
        let html = b"<script src='vendor/three-r128/three.min.js'></script><script src='vendor/three-r187/three.min.js'></script>";
        let mixed = String::from_utf8(package("index.html", html.to_vec(), crate::MAX_ARCHIVE_BYTES).unwrap()).unwrap();
        assert!(mixed.contains(CURRENT_LICENSE) && mixed.contains(LICENSE));
        assert_eq!(mixed.matches("data:text/javascript;base64,").count(), 2);
    }

    /// The project's own copy is inlined only where the relative path names it from that page.
    #[test]
    fn the_projects_copy_is_found_relative_to_the_page() {
        for (page, src) in [("index.html", "vendor/three-r128/three.min.js"), ("index.html", "./vendor/three-r128/three.min.js"), ("a/b.html", "../vendor/three-r128/three.min.js")] {
            let out = package(page, format!("<script src='{src}'></script>").into_bytes(), 2_000_000).unwrap();
            assert!(std::str::from_utf8(&out).unwrap().contains("data:text/javascript;base64,"), "{page} {src}");
        }
        for (page, src) in [("a/b.html", "vendor/three-r128/three.min.js"), ("index.html", "../vendor/three-r128/three.min.js"), ("index.html", "/vendor/three-r128/three.min.js"), ("index.html", "vendor/three-r128/three.min.js?v=1"), ("index.html", "vendor/three-r128/LICENSE")] {
            let html = format!("<script src='{src}'></script>");
            assert_eq!(package(page, html.clone().into_bytes(), 2_000_000).unwrap(), html.as_bytes(), "{page} {src}");
        }
        assert!(is_library_file("vendor/three-r128/OrbitControls.js") && !is_library_file("vendor/three-r128/other.js") && !is_library_file("x/vendor/three-r128/three.min.js"));
    }

    #[test]
    fn matches_only_the_pinned_classic_script_element() {
        for html in [
            format!("<!-- <script src='{PIN}'></script> -->"),
            format!("<script>const x = '<script src=\"{PIN}\">';</script>"),
            format!("<textarea><script src='{PIN}'></script></textarea>"),
            format!("<script type=module src='{PIN}'></script>"),
            format!("<script integrity=sha512-incorrect src='{PIN}'></script>"),
            "<script src='https://unpkg.com/three@0.129.0/build/three.min.js'></script>".into(),
            "<script src='three.min.js'></script>".into(),
        ] {
            assert_eq!(
                package("a.html", html.as_bytes().to_vec(), 200).unwrap(),
                html.as_bytes()
            );
        }
        let integrity = format!("sha256-{}", STANDARD.encode(Sha256::digest(THREE)));
        let html =
            format!("<script defer nonce='abc' src='{PIN}' integrity='{integrity}'></script>");
        let output = package("nested/page.HTM", html.as_bytes().to_vec(), 2_000_000).unwrap();
        let page = std::str::from_utf8(&output).unwrap();
        assert!(
            page.contains(&integrity)
                && page.contains("defer")
                && page.contains("nonce=")
                && page.contains("data:text/javascript;base64,")
        );
        assert_eq!(package("a.htm", output.clone(), 2_000_000).unwrap(), output);
        assert!(matches!(
            package("a.html", html.into_bytes(), 2000),
            Err(WorkspaceError::FileTooLarge)
        ));
    }
}
