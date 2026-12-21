//! `check_web` against the fixture page `tests/fixtures/web_check/` (one working and one broken
//! button, a named field) in the real system WebKit, and against pages that try to leave the
//! machine. Skipped (with a SKIPPED line) when swiftc is not installed.

use std::io::Read;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use crate::exec::uuid4_hex;
use crate::web::{loopback_port, refusal_for_test, resolve, valid_steps_for_test, MAX_STEPS, MAX_STEP_SECONDS, WEB_CHECK_DIR};
use crate::workspace::{which, HostConfig, Workspace};

struct Temp(PathBuf);

impl Temp {
    fn new() -> Temp {
        let path = std::env::temp_dir().join(format!("earendel-web-test-{}", &uuid4_hex()[..12]));
        std::fs::create_dir_all(&path).unwrap();
        Temp(path.canonicalize().unwrap())
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").canonicalize().unwrap()
}

fn open(root: &Path) -> Option<Workspace> {
    if which("swiftc").is_none() && !Path::new("/usr/bin/swiftc").exists() {
        eprintln!("SKIPPED: swiftc unavailable");
        return None;
    }
    let python = ["/opt/homebrew/bin/python3", "/usr/bin/python3"].iter().find(|p| Path::new(p).exists()).unwrap().to_string();
    let config = HostConfig { python, support_dir: Some(repo().join("scripts/developer-support")) };
    if !frames_render(&config) {
        eprintln!("SKIPPED: the screen is locked or asleep, WebKit renders no frame (no_frames)");
        return None;
    }
    Some(Workspace::new(root, &config).expect("workspace"))
}

/// Whether the host's browser can see a page run on this Mac now: once per test process, on a
/// probe page. A locked screen renders no frame (measured 2026-11-24); every page check then
/// reports `no_frames`, which these tests would read as failures of the code.
fn frames_render(config: &HostConfig) -> bool {
    static SEEN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SEEN.get_or_init(|| {
        let temp = Temp::new();
        std::fs::write(temp.0.join("index.html"), "<!doctype html><p>probe</p>").unwrap();
        let mut ws = Workspace::new(&temp.0, config).expect("workspace");
        ws.check_web("", &json!([]), None).map(|r| r["reason"] != json!("no_frames")).unwrap_or(true)
    })
}

fn fixture(root: &Path) {
    for name in ["index.html", "app.js", "style.css"] {
        std::fs::copy(repo().join("tests/fixtures/web_check").join(name), root.join(name)).unwrap();
    }
}

fn step(action: &str, target: &str, text: &str) -> Value {
    json!({"action": action, "target": target, "text": text})
}

fn page_text(result: &Value) -> String {
    result["text"].as_str().unwrap_or("").to_owned()
}

#[test]
fn working_button_and_field_show_their_result() {
    let temp = Temp::new();
    fixture(&temp.0);
    let Some(mut ws) = open(&temp.0) else { return };
    let steps = json!([step("click", "Aggiungi", ""), step("click", "aggiungi", ""), step("type", "Nome", "Mario"), step("click", "Saluta", "")]);
    let result = ws.check_web("", &steps, None).unwrap();
    assert_eq!(result["ok"], json!(true), "{result}");
    assert_eq!(result["reason"], Value::Null);
    assert!(page_text(&result).contains("Clic: 2"), "{result}");
    assert!(page_text(&result).contains("Ciao Mario!"), "{result}");
    assert_eq!(result["console"], json!([]));
    assert_eq!(result["status"], json!(200));
    let names: Vec<&str> = result["controls"].as_array().unwrap().iter().filter_map(|c| c["name"].as_str()).collect();
    assert_eq!(names, ["Aggiungi", "Azzera", "Nome", "Saluta"]);
    // The screenshot is a PNG under build/, read back through the no-follow reader.
    assert_eq!(result["screenshot"], json!(format!("{WEB_CHECK_DIR}/screenshot.png")));
    let png = ws.read_output_bytes(&format!("{WEB_CHECK_DIR}/screenshot.png"), 16 * 1024 * 1024).unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    let served: Vec<&str> = result["served"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(served.contains(&"/app.js") && served.contains(&"/style.css"), "{result}");
}

#[test]
fn uncaptured_webgpu_validation_reaches_the_report_without_changing_success() {
    let temp = Temp::new();
    let page = r#"<!doctype html><body>starting<script>
    (async () => {
        const adapter = await navigator.gpu?.requestAdapter();
        if (!adapter) { document.body.innerText = 'no adapter'; return; }
        const device = await adapter.requestDevice();
        const layout = device.createBindGroupLayout({entries: [
            {binding: 0, visibility: GPUShaderStage.COMPUTE, buffer: {type: 'uniform', minBindingSize: 64}}
        ]});
        const invalid = size => {
            const buffer = device.createBuffer({size, usage: GPUBufferUsage.UNIFORM});
            device.createBindGroup({layout, entries: [{binding: 0, resource: {buffer}}]});
        };
        device.pushErrorScope('validation');
        invalid(32);
        if (!(await device.popErrorScope())) throw Error('expected a scoped validation error');
        device.addEventListener('uncapturederror', e => {
            document.body.innerText = e.error.constructor.name + ': ' + e.error.message;
        });
        invalid(16);
        invalid(16);
    })();
    </script>"#;
    std::fs::write(temp.0.join("index.html"), page).unwrap();
    let Some(mut ws) = open(&temp.0) else { return };
    let result = ws.check_web("", &json!([]), None).unwrap();
    assert_eq!(result["ok"], true, "{result}");
    assert_eq!(result["console"], json!([]));
    let message = page_text(&result);
    if message == "no adapter" {
        eprintln!("SKIPPED: WebKit has no WebGPU adapter");
        return;
    }
    assert!(message.starts_with("GPUValidationError:"), "{result}");
    assert_eq!(result["webgpu"], json!([message]), "{result}");
}

#[test]
fn broken_button_is_a_page_error_and_changes_nothing() {
    let temp = Temp::new();
    fixture(&temp.0);
    let Some(mut ws) = open(&temp.0) else { return };
    let steps = json!([step("click", "Aggiungi", ""), step("click", "Azzera", "")]);
    let result = ws.check_web("", &steps, None).unwrap();
    assert_eq!(result["ok"], json!(false), "{result}");
    assert_eq!(result["reason"], json!("page_errors"));
    assert!(result["console"].to_string().contains("resetCounter"), "{result}");
    // Every step was done; the broken handler left the count where it was.
    assert_eq!(result["steps"].as_array().unwrap().len(), 2);
    assert!(page_text(&result).contains("Clic: 1"), "{result}");
}

#[test]
fn a_missing_control_stops_the_script_and_names_what_is_there() {
    let temp = Temp::new();
    fixture(&temp.0);
    let Some(mut ws) = open(&temp.0) else { return };
    let steps = json!([step("click", "Elimina", ""), step("click", "Aggiungi", "")]);
    let result = ws.check_web("", &steps, None).unwrap();
    assert_eq!(result["reason"], json!("step_failed"), "{result}");
    let rows = result["steps"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["error"], json!("not_found"));
    assert!(rows[0]["detail"].as_str().unwrap().contains("Aggiungi"));
    assert!(page_text(&result).contains("Clic: 0"));
}

#[test]
fn a_missing_script_file_is_reported() {
    let temp = Temp::new();
    fixture(&temp.0);
    std::fs::remove_file(temp.0.join("app.js")).unwrap();
    let Some(mut ws) = open(&temp.0) else { return };
    let result = ws.check_web("", &json!([]), None).unwrap();
    assert_eq!(result["reason"], json!("page_errors"), "{result}");
    assert_eq!(result["missing"], json!(["/app.js"]));
}

#[test]
fn blob_export_records_bytes_separately_from_an_error_after_the_click() {
    let dir = Temp::new();
    let Some(mut ws) = open(&dir.0) else { return };
    ws.write_file("index.html", r#"<!doctype html><body>
        <button onclick="save()">Export</button>
        <script>function save() {
          const a = document.createElement('a');
          a.download = 'lab.csv';
          a.href = URL.createObjectURL(new Blob(['item,qty\nAcqua,12\n'], {type:'text/csv'}));
          a.click();
          throw new Error('receipt failed');
        }</script></body>"#).unwrap();
    let result = ws.check_web("index.html", &json!([step("click", "Export", "")]), None).unwrap();
    assert_eq!(result["reason"], "page_errors", "{result}");
    assert!(result["console"].to_string().contains("receipt failed"), "{result}");
    assert_eq!(result["blocked"], json!([]), "{result}");
    assert_eq!(result["downloads"], json!([{"name":"lab.csv", "state":"received", "bytes":18,
        "sha256":"5aff4e8687481d7808f39e710f1ff340752c1bb852f529d2274183563223b0ec"}]), "{result}");
    assert!(!dir.0.join("lab.csv").exists());
}

#[test]
fn blob_exports_refuse_oversize_files_and_keep_foreign_downloads_blocked() {
    let dir = Temp::new();
    let Some(mut ws) = open(&dir.0) else { return };
    let trap = TcpListener::bind("127.0.0.1:0").unwrap();
    trap.set_nonblocking(true).unwrap();
    let page = r#"<!doctype html><body>
        <a download="big.bin" id="big">Big</a>
        <script>big.href=URL.createObjectURL(new Blob([new Uint8Array(4194305)]))</script>
        <a download="other.csv" href="http://TRAP/foreign.csv">External</a></body>"#;
    ws.write_file("index.html", &page.replace("TRAP", &trap.local_addr().unwrap().to_string())).unwrap();
    let result = ws.check_web("index.html", &json!([step("click", "Big", ""), step("click", "External", "")]), None).unwrap();
    assert_eq!(result["downloads"][0]["state"], "too_large", "{result}");
    assert!(result["downloads"][0].get("sha256").is_none());
    assert_eq!(result["downloads"].as_array().unwrap().len(), 1);
    assert!(result["blocked"].to_string().contains("/foreign.csv"), "{result}");
    assert_eq!(trap.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
    assert!(!dir.0.join("big.bin").exists());
}

#[test]
fn nothing_leaves_the_page_origin() {
    // A second local listener stands for the network: no request of the page may reach it.
    let trap = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = trap.local_addr().unwrap().port();
    trap.set_nonblocking(true).unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let (counter, stop) = (hits.clone(), Arc::new(std::sync::atomic::AtomicBool::new(false)));
    let stopped = stop.clone();
    let watcher = std::thread::spawn(move || {
        while !stopped.load(Ordering::SeqCst) {
            if let Ok((mut stream, _)) = trap.accept() {
                counter.fetch_add(1, Ordering::SeqCst);
                let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
                let _ = stream.read(&mut [0u8; 64]);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    });
    let temp = Temp::new();
    let page = "<!doctype html><title>Fuori</title><p id=o>start</p>\
        <img src=\"http://127.0.0.1:TRAP/i.png\"><img src=\"http://localhost:TRAP/j.png\"><iframe src=\"http://127.0.0.1:TRAP/f\"></iframe>\
        <button onclick=\"fetch('http://127.0.0.1:TRAP/x').then(()=>o.textContent='LEAKED').catch(()=>o.textContent='fermato')\">Scarica</button>\
        <button onclick=\"new WebSocket('ws://127.0.0.1:TRAP/w')\">Collega</button>\
        <button onclick=\"location.href='http://127.0.0.1:TRAP/js'\">Vai</button>\
        <a href=\"http://localhost:TRAP/nav\">Esci</a>\
        <form action=\"http://127.0.0.1:TRAP/f\" method=post><input name=q aria-label=Cerca><button>Invia</button></form>\
        <form id=g action=\"http://127.0.0.1:TRAP/g\"></form><button onclick=\"g.submit()\">Manda</button>";
    std::fs::write(temp.0.join("index.html"), page.replace("TRAP", &port.to_string())).unwrap();
    let Some(mut ws) = open(&temp.0) else {
        stop.store(true, Ordering::SeqCst);
        return;
    };
    let steps = json!([step("click", "Scarica", ""), step("click", "Collega", ""), step("click", "Vai", ""),
                       step("click", "Esci", ""), step("type", "Cerca", "x"), step("press", "Cerca", "Enter"), step("click", "Manda", "")]);
    let result = ws.check_web("", &steps, None).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    stop.store(true, Ordering::SeqCst);
    watcher.join().unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 0, "a request reached the trap: {result}");
    assert!(page_text(&result).contains("fermato"), "{result}");
    assert!(!result["blocked"].as_array().unwrap().is_empty(), "{result}");
}

#[test]
fn local_web_checks_keep_the_query_and_fragment_out_of_the_file_name() {
    let temp = Temp::new();
    let dir = temp.0.join("pages");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("report.htm"), r#"<!doctype html><body><script>
        document.body.textContent = new URLSearchParams(location.search).get("unit") + location.hash;
    </script></body>"#).unwrap();
    std::fs::write(dir.join("data.txt"), "plain text").unwrap();
    let Some(mut ws) = open(&temp.0) else { return };
    let path = "pages/report.htm?unit=metres%20per%20second#details";
    let page = ws.check_web(path, &json!([]), None).unwrap();
    assert_eq!(page["ok"], true, "{page}");
    assert_eq!(page["text"], "metres per second#details", "{page}");
    for bad in ["missing.html?unit=m", "pages/data.txt?name=report.html", "pages/../pages/report.htm#x"] {
        assert_eq!(ws.check_web(bad, &json!([]), None).unwrap()["reason"], "no_page", "{bad}");
    }
}

#[test]
fn refuses_what_it_cannot_run() {
    let temp = Temp::new();
    std::fs::write(temp.0.join("main.py"), "print(1)\n").unwrap();
    let Some(mut ws) = open(&temp.0) else { return };
    assert_eq!(ws.check_web("", &json!([]), None).unwrap()["reason"], json!("no_page"));
    std::fs::write(temp.0.join("index.html"), "<p>x</p>").unwrap();
    for steps in [json!("click"), json!([{"action": "swipe", "target": "x", "text": ""}]), json!([{"action": "type", "text": "x"}]),
                  Value::Array(vec![step("click", "a", ""); 11])] {
        assert_eq!(ws.check_web("", &steps, None).unwrap()["reason"], json!("invalid_steps"), "{steps}");
    }
    assert_eq!(ws.check_web("../x.html", &json!([]), None).unwrap()["reason"], json!("no_page"));
    assert_eq!(ws.check_web("missing.html", &json!([]), None).unwrap()["reason"], json!("no_page"));
}

#[test]
fn the_server_serves_only_listed_sources() {
    let files = vec!["index.html".to_owned(), "css/site.css".to_owned(), "docs/index.html".to_owned()];
    assert_eq!(resolve("/", &files).as_deref(), Some("index.html"));
    assert_eq!(resolve("/css/site.css?v=2#x", &files).as_deref(), Some("css/site.css"));
    assert_eq!(resolve("/docs/", &files).as_deref(), Some("docs/index.html"));
    assert_eq!(resolve("/%63ss/site.css", &files).as_deref(), Some("css/site.css"));
    for refused in ["/../index.html", "/css/../index.html", "/%2e%2e/index.html", "//etc/passwd", "/.earendel/ARC.md", "index.html", "/missing.js"] {
        assert_eq!(resolve(refused, &files), None, "{refused}");
    }
}

#[test]
fn pinned_three_scripts_run_offline_and_export_in_the_page_without_enlarging_its_source() {
    let temp = Temp::new();
    let Some(mut ws) = open(&temp.0) else { return };
    let html = r#"<!doctype html><body><script integrity="sha256-knS7zsjZYWhibHMrXTHHdaqM+36qBZm+wMF1kIosHOI=" src="https://cdnjs.cloudflare.com/ajax/libs/three.js/r128/three.min.js"></script><script integrity="sha256-ArtK3nEPPmBzKeN6IfCYvDrHDrbjPa+KZeefTbeF57I=" src="https://unpkg.com/three@0.128.0/examples/js/controls/OrbitControls.js"></script><script>document.body.textContent = THREE.REVISION + " " + typeof THREE.OrbitControls</script></body>"#;
    ws.write_file("demo.html", html).unwrap();
    let report = ws.check_web("demo.html", &json!([]), None).unwrap();
    assert_eq!(report["ok"], json!(true), "{report}");
    assert!(page_text(&report).contains("128 function"), "{report}");
    assert_eq!(ws.read_file("demo.html").unwrap(), html);

    let zip = temp.0.join(".earendel/test-export.zip");
    std::fs::write(&zip, ws.export_zip().unwrap()).unwrap();
    let out = std::process::Command::new("/usr/bin/unzip").arg("-p").arg(zip).arg("demo.html").output().unwrap();
    assert!(out.status.success());
    assert_eq!(out.stdout, crate::offline_html::package("demo.html", html.as_bytes().to_vec(), crate::MAX_ARCHIVE_BYTES).unwrap());
    let page = std::str::from_utf8(&out.stdout).unwrap();
    assert!(!page.contains("https://cdnjs.cloudflare.com"));
    assert!(!page.contains("https://unpkg.com"));
    assert!(page.contains("Permission is hereby granted"));
    assert!(page.len() > 600_000);
}

// Animation loops (lavori-veloci, 2026-11-24): a page is checked while its frames run, as a
// person sees it, not only at load. The spinning-top page of Qwen3.6 35B Q8 failed in its loop.

#[test]
fn the_animation_loop_runs_while_the_page_is_checked() {
    let temp = Temp::new();
    let page = "<!doctype html><title>Frames</title><p id=o>0</p><script>let n=0;function f(){n++;o.textContent='frames '+n;requestAnimationFrame(f)}requestAnimationFrame(f)</script>";
    std::fs::write(temp.0.join("index.html"), page).unwrap();
    let Some(mut ws) = open(&temp.0) else { return };
    let result = ws.check_web("", &json!([]), None).unwrap();
    let frames: u32 = page_text(&result).trim_start_matches("frames ").trim().parse().unwrap_or(0);
    assert!(frames >= 20, "the loop ran {frames} frames: {result}");
}

#[test]
fn an_error_in_a_later_animation_frame_fails_the_page() {
    let temp = Temp::new();
    let page = "<!doctype html><title>Loop</title><p id=o>ok</p><script>let n=0;function f(){n++;if(n===10){undefinedRotate(n)}requestAnimationFrame(f)}requestAnimationFrame(f)</script>";
    std::fs::write(temp.0.join("index.html"), page).unwrap();
    let Some(mut ws) = open(&temp.0) else { return };
    let result = ws.check_web("", &json!([]), None).unwrap();
    assert_eq!(result["reason"], json!("page_errors"), "{result}");
    assert!(result["console"].to_string().contains("undefinedRotate"), "{result}");
}

fn timed(action: &str, target: &str, text: &str, seconds: f64) -> Value {
    json!({"action": action, "target": target, "text": text, "seconds": seconds})
}

fn number_in(text: &str, label: &str) -> f64 {
    let rest = &text[text.find(label).unwrap_or_else(|| panic!("{label} in {text}")) + label.len()..];
    rest.trim().split_whitespace().next().unwrap().parse().unwrap()
}

#[test]
fn a_held_key_acts_on_every_frame_and_each_step_reports_its_page_text() {
    let temp = Temp::new();
    // One handler reads e.key, the other e.keyCode, as pages written either way do.
    let page = "<!doctype html><title>Quota</title><p id=o></p><script>const down={};let alt=100,speed=50;\
        addEventListener('keydown',e=>{down[e.key]=true;if(e.keyCode===87)speed+=1});addEventListener('keyup',e=>{down[e.key]=false});\
        function f(){if(down.ArrowUp)alt+=1;o.textContent='Quota '+alt+' Motore '+speed;requestAnimationFrame(f)}requestAnimationFrame(f)</script>";
    std::fs::write(temp.0.join("index.html"), page).unwrap();
    let Some(mut ws) = open(&temp.0) else { return };
    let steps = json!([timed("hold", "", "ArrowUp", 1.0), step("press", "", "w"), timed("wait", "", "", 0.5)]);
    let result = ws.check_web("", &steps, None).unwrap();
    assert_eq!(result["ok"], json!(true), "{result}");
    let rows = result["steps"].as_array().unwrap();
    let before = number_in(result["text_before"].as_str().unwrap(), "Quota");
    let held = number_in(rows[0]["page_text"].as_str().unwrap(), "Quota");
    assert!(held - before >= 20.0, "held 1 s: {before} -> {held}: {result}");
    assert_eq!(number_in(rows[1]["page_text"].as_str().unwrap(), "Motore"), 51.0, "{result}");
    // Released: the value stays where the hold left it.
    assert_eq!(number_in(rows[2]["page_text"].as_str().unwrap(), "Quota"), number_in(rows[1]["page_text"].as_str().unwrap(), "Quota"), "{result}");
    assert!(result["frames"].as_u64().unwrap_or(0) >= 30, "{result}");
}

#[test]
fn a_drag_on_the_canvas_reaches_pointer_and_mouse_handlers() {
    let temp = Temp::new();
    let page = "<!doctype html><title>Vista</title><p id=o>angolo 0 zoom 0</p><canvas id=c width=600 height=400></canvas><script>\
        let a=0,m=0,x=null,mx=null;c.addEventListener('pointerdown',e=>{if(e.pointerType)x=e.clientX});\
        document.addEventListener('pointermove',e=>{if(x!==null){a+=e.clientX-x;x=e.clientX}});document.addEventListener('pointerup',()=>x=null);\
        c.addEventListener('mousedown',e=>mx=e.clientX);addEventListener('mousemove',e=>{if(mx!==null&&e.buttons===1){m+=e.clientX-mx;mx=e.clientX}});addEventListener('mouseup',()=>mx=null);\
        setInterval(()=>o.textContent='angolo '+a+' zoom '+m,50)</script>";
    std::fs::write(temp.0.join("index.html"), page).unwrap();
    let Some(mut ws) = open(&temp.0) else { return };
    let result = ws.check_web("", &json!([step("drag", "", "200,0")]), None).unwrap();
    assert_eq!(result["ok"], json!(true), "{result}");
    let text = result["steps"][0]["page_text"].as_str().unwrap().to_owned();
    assert!((number_in(&text, "angolo") - 200.0).abs() < 20.0, "{result}");
    assert!((number_in(&text, "zoom") - 200.0).abs() < 20.0, "{result}");
}

#[test]
fn a_drag_observes_the_caption_deferred_until_after_release() {
    let temp = Temp::new();
    let page = r#"<!doctype html><p id="caption">idle</p><canvas width="600" height="400"></canvas>
        <script>
        const label = document.querySelector('#caption');
        let start;
        addEventListener('pointerdown', e => start = e.clientX);
        addEventListener('pointerup', e => {
          label.textContent = 'up ' + (e.clientX - start);
          setTimeout(() => label.textContent += ' committed', 900);
        });
        </script>"#;
    std::fs::write(temp.0.join("index.html"), page).unwrap();
    let Some(mut ws) = open(&temp.0) else { return };
    let result = ws.check_web("", &json!([step("drag", "", "160,0")]), None).unwrap();
    assert_eq!(result["ok"], json!(true), "{result}");
    assert!(result["steps"][0]["page_text"].as_str().unwrap().contains("up 160 committed"), "{result}");
}

// Defect 2 (lavori-veloci, 2026-11-24): a page meant to work offline that takes a library from a
// CDN. Tested with libraries Earendel does not supply (only Three.js r128 is pinned), with every
// request outside the page blocked as always.
#[test]
fn a_page_that_needs_a_library_from_a_cdn_fails_offline() {
    for page in [
        // A classic script, used at load (Chart.js).
        "<!doctype html><title>Grafico</title><canvas id=c></canvas><script src=\"https://cdn.jsdelivr.net/npm/chart.js@4.4.0/dist/chart.umd.min.js\"></script>\
         <script>new Chart(c, {type: 'bar', data: {labels: ['a'], datasets: [{data: [1]}]}})</script>",
        // A module import (d3), and a page that would survive the missing library without an error.
        "<!doctype html><title>Mappa</title><p id=o>pronto</p><script type=module>import * as d3 from 'https://cdn.jsdelivr.net/npm/d3@7/+esm'; o.textContent = d3.version</script>",
        "<!doctype html><title>Stile</title><link rel=stylesheet href=\"https://cdn.jsdelivr.net/npm/bootstrap@5.3.0/dist/css/bootstrap.min.css\"><p>pronto</p>",
        "<!doctype html><title>Muto</title><p>pronto</p><script src=\"https://unpkg.com/lodash@4.17.21/lodash.min.js\" onerror=\"void 0\"></script>",
    ] {
        let temp = Temp::new();
        std::fs::write(temp.0.join("index.html"), page).unwrap();
        let Some(mut ws) = open(&temp.0) else { return };
        let result = ws.check_web("", &json!([]), None).unwrap();
        assert_eq!(result["reason"], json!("page_errors"), "{page}\n{result}");
        assert!(result["console"].to_string().contains("https://"), "the failed address is named: {result}");
        assert!(result["console"][0]["text"].as_str().unwrap().contains("write that code into the page itself"), "{result}");
        assert_eq!(result["internet"].as_array().unwrap().len(), 1, "{result}");
    }
}

// Live, Qwen3.8 27B Q8_0 (lavori-veloci 2026-11-24): the contract clicked «topo», a thing drawn in a
// canvas scene, which no accessibility name can reach; the page was refused and rewritten. On a page
// with no control at all, a click on a name it does not have is a click on its drawing. A page with
// controls still fails on a missing name.
#[test]
fn a_named_click_on_a_page_without_controls_lands_on_its_drawing() {
    let temp = Temp::new();
    let page = "<!doctype html><title>Scena</title><p id=o>ferma</p><canvas id=c width=500 height=300></canvas>\
        <script>let on=false;c.addEventListener('click',()=>{on=!on;o.textContent=on?'gira':'ferma'})</script>";
    std::fs::write(temp.0.join("index.html"), page).unwrap();
    let Some(mut ws) = open(&temp.0) else { return };
    let result = ws.check_web("", &json!([step("click", "trottola", "")]), None).unwrap();
    assert_eq!(result["ok"], json!(true), "{result}");
    assert_eq!(result["steps"][0]["page_text"], json!("gira"), "{result}");
    assert_eq!(result["steps"][0]["on"], json!("drawing"), "{result}");
    std::fs::write(temp.0.join("index.html"), page.replace("<canvas", "<button>Avvia</button><canvas")).unwrap();
    let result = ws.check_web("", &json!([step("click", "trottola", "")]), None).unwrap();
    assert_eq!(result["reason"], json!("step_failed"), "{result}");
}

// Live, Qwen3.8 27B Q8_0 (lavori-veloci 2026-11-24): a job that ended without verification offered
// «sorgenti-incompleti.zip»; its page still named earendel:three/… and, opened from disk, THREE was
// undefined. Incomplete sources are packaged as the verified export is; the report keeps the
// authored bytes' hashes.
#[test]
fn incomplete_sources_carry_the_pinned_scripts_too() {
    let temp = Temp::new();
    let Some(mut ws) = open(&temp.0) else { return };
    let html = r#"<!doctype html><script src="earendel:three/r128/three.min.js"></script><script>document.title = THREE.REVISION</script>"#;
    ws.write_file("index.html", html).unwrap();
    let exported = ws.export_source_zip("review_failed").unwrap();
    let zip = temp.0.join(".earendel/test-sources.zip");
    std::fs::write(&zip, &exported.payload).unwrap();
    let out = std::process::Command::new("/usr/bin/unzip").arg("-p").arg(&zip).arg("sources/index.html").output().unwrap();
    let page = String::from_utf8(out.stdout).unwrap();
    assert!(!page.contains("earendel:three"), "the pinned script is inside the page");
    assert!(page.contains("data:text/javascript;base64,") && page.contains("Permission is hereby granted"));
    assert_eq!(exported.sources[0].2, crate::workspace::digest(html.as_bytes()), "the report lists the authored source");
}

// Live 2026-11-29 (prova-dal-vivo J1): the model is told to name the project's copy of the library by
// a relative path. Earendel's side browser shows that page before and after the copy is placed.
#[test]
fn a_page_naming_the_projects_library_copy_runs_in_the_host_browser() {
    let temp = Temp::new();
    let Some(mut ws) = open(&temp.0) else { return };
    let html = r#"<!doctype html><title>t</title><script src="vendor/three-r128/three.min.js"></script><script src="vendor/three-r128/OrbitControls.js"></script><script>document.title = THREE.REVISION + typeof THREE.OrbitControls</script>"#;
    ws.write_file("index.html", html).unwrap();
    for round in ["before", "after"] {
        let result = ws.check_web("", &json!([]), None).unwrap();
        assert_eq!((result["ok"].clone(), result["title"].clone()), (json!(true), json!("128function")), "{round}: {result}");
        assert!(!ws.bring_libraries().unwrap().is_empty() || round == "after");
    }
    assert!(temp.0.join("vendor/three-r128/three.min.js").is_file());
}

/// Replays a delivered page through the host's browser check, for evidence (not a gate):
/// `EARENDEL_REPLAY_PAGE=<file.html> EARENDEL_REPLAY_STEPS='<json steps>' cargo test -p earendel-sandbox
/// --lib replay_a_page -- --ignored --nocapture`.
#[test]
#[ignore]
fn replay_a_page() {
    let (Ok(page), Ok(steps)) = (std::env::var("EARENDEL_REPLAY_PAGE"), std::env::var("EARENDEL_REPLAY_STEPS")) else { return };
    let temp = Temp::new();
    std::fs::copy(&page, temp.0.join("index.html")).unwrap();
    let Some(mut ws) = open(&temp.0) else { return };
    let steps: Value = serde_json::from_str(&steps).unwrap();
    println!("REPLAY {}", ws.check_web("", &steps, None).unwrap());
}

// The person sends a request and walks away; the display sleeps and the Mac locks (live, 2026-11-24:
// no frame, every page «not verified»). With the window not shown, as then, the page still runs its
// animation frames on timers: a loop error is caught and a held key still acts. One process runs
// these with the environment switch, so they are serialized by a lock.
static HIDDEN: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn hidden<T>(f: impl FnOnce() -> T) -> T {
    let _guard = HIDDEN.lock().unwrap_or_else(|e| e.into_inner());
    std::env::set_var("EARENDEL_WEB_CHECK_HIDDEN", "1");
    let out = f();
    std::env::remove_var("EARENDEL_WEB_CHECK_HIDDEN");
    out
}

#[test]
fn a_hidden_drag_reaches_the_last_move_and_releases_the_pointer() {
    let temp = Temp::new();
    let Some(mut ws) = open(&temp.0) else { return };
    ws.write_file("index.html", r#"<!doctype html><body><canvas width=600 height=400></canvas><p id=out>Waiting</p>
        <script>
        let x, moves = 0;
        addEventListener('pointerdown', e => x=e.clientX);
        addEventListener('pointermove', e => { if(e.buttons===1) moves++; });
        addEventListener('pointerup', e => out.textContent='Moved '+(e.clientX-x)+' in '+moves+' steps');
        </script></body>"#).unwrap();
    let result = hidden(|| ws.check_web("index.html", &json!([step("drag", "", "120,0")]), None).unwrap());
    assert_eq!(result["frames_source"], "timers", "{result}");
    assert_eq!(result["ok"], true, "{result}");
    assert!(page_text(&result).contains("Moved 120 in 12 steps"), "{result}");
}

#[test]
fn with_the_window_hidden_the_page_still_runs_its_frames_and_errors_are_caught() {
    let temp = Temp::new();
    let Some(mut ws) = open(&temp.0) else { return };
    let page = "<!doctype html><title>Loop</title><p id=o>0</p><script>let n=0;function f(){n++;o.textContent='frames '+n;if(n===12){undefinedRotate(n)}requestAnimationFrame(f)}requestAnimationFrame(f)</script>";
    std::fs::write(temp.0.join("index.html"), page).unwrap();
    let result = hidden(|| ws.check_web("", &json!([timed("wait", "", "", 1.0)]), None).unwrap());
    assert_eq!(result["frames_source"], json!("timers"), "{result}");
    assert_eq!(result["reason"], json!("page_errors"), "{result}");
    assert!(result["console"].to_string().contains("undefinedRotate"), "{result}");

    let page = "<!doctype html><title>Quota</title><p id=o></p><script>const down={};let alt=100;\
        addEventListener('keydown',e=>{down[e.key]=true});addEventListener('keyup',e=>{down[e.key]=false});\
        function f(){if(down.ArrowUp)alt+=1;o.textContent='Quota '+alt;requestAnimationFrame(f)}requestAnimationFrame(f)</script>";
    std::fs::write(temp.0.join("index.html"), page).unwrap();
    let result = hidden(|| ws.check_web("", &json!([timed("hold", "", "ArrowUp", 1.0)]), None).unwrap());
    assert_eq!(result["ok"], json!(true), "{result}");
    let before = number_in(result["text_before"].as_str().unwrap(), "Quota");
    let held = number_in(result["steps"][0]["page_text"].as_str().unwrap(), "Quota");
    assert!(held - before >= 5.0, "held 1 s hidden: {before} -> {held}: {result}");
}

/// Football on build 23: `{"action":"press","text":"Space"}` (no target) was refused three times. The
/// names models write are accepted and a press, hold, click or wait may have no target.
#[test]
fn the_step_names_models_write_are_accepted() {
    let steps = json!([{"action": "press", "text": "Space"}, {"action": "key", "key": "ArrowLeft"}, {"action": "sleep", "seconds": 2},
                       {"action": "tap", "target": "GIOCA"}, {"action": "hold", "key": "ArrowUp", "seconds": 1.5}, {"action": "fill", "target": "Nome", "text": "Ada"}]);
    let valid = crate::web::valid_steps_for_test(&steps).expect("valid");
    let shape: Vec<(String, String, String)> = valid.iter().map(|s| (s["action"].as_str().unwrap().into(), s["target"].as_str().unwrap().into(), s["text"].as_str().unwrap().into())).collect();
    assert_eq!(shape, vec![("press".into(), "".into(), "Space".into()), ("press".into(), "".into(), "ArrowLeft".into()), ("wait".into(), "".into(), "".into()),
                           ("click".into(), "GIOCA".into(), "".into()), ("hold".into(), "".into(), "ArrowUp".into()), ("type".into(), "Nome".into(), "Ada".into())]);
    assert_eq!(valid[2]["seconds"], json!(2.0));
}

#[test]
fn wait_for_visible_text_keeps_distinct_conditions_within_the_existing_time_budget() {
    let rows = json!([{"action":"wait_for", "text":"First stage", "seconds":20},
                      {"action":"wait_for", "text":"Second stage", "seconds":30}]);
    let steps = valid_steps_for_test(&rows).expect("two distinct observations");
    assert_eq!(steps.len(), 2);
    assert_eq!(steps[1]["seconds"], 30.0);
    assert!(refusal_for_test(&json!([{"action":"wait_for","text":"  "}])).contains("text"));
    assert!(refusal_for_test(&json!([{"action":"wait_for","text":"Done","seconds":49},
                                    {"action":"hold","text":"Enter","seconds":2}])).contains("50"));
    assert!(refusal_for_test(&json!([{"action":"wait_for","text":"Done","seconds":-1}])).contains("seconds"));
}

#[test]
fn wait_for_visible_text_observes_a_delayed_result_and_fails_on_hidden_text() {
    let dir = Temp::new();
    let Some(mut ws) = open(&dir.0) else { return };
    ws.write_file("index.html", r#"<!doctype html><body>
        <button onclick="setTimeout(()=>document.getElementById('out').textContent='Saved 4 records', 650)">Start</button>
        <p id="out">Ready</p><p hidden>Never visible</p></body>"#).unwrap();
    let observed = ws.check_web("index.html", &json!([
        {"action":"click","target":"Start"},
        {"action":"wait_for","text":"saved   4 RECORDS","seconds":8}
    ]), None).unwrap();
    assert_eq!(observed["ok"], true, "{observed}");
    let row = &observed["steps"][1];
    assert!(row["page_text"].as_str().unwrap().contains("Saved 4 records"));
    assert!(row["waited_ms"].as_u64().unwrap() < 8000, "{row}");
    let missed = ws.check_web("index.html", &json!([
        {"action":"wait_for","text":"Never visible","seconds":0.25}
    ]), None).unwrap();
    assert_eq!(missed["reason"], "step_failed", "{missed}");
    assert_eq!(missed["steps"][0]["error"], "text_not_seen", "{missed}");
}

/// final2 (progetto-465069ed0c5c, 2026-11-25): «wait 90» and «press + ten waits of 5» were refused
/// as invalid_steps although the limits were in the description. A long wait runs as the longest
/// one, consecutive waits are one wait, and what is still refused says why.
#[test]
fn long_and_repeated_waits_run_as_the_longest_wait() {
    let steps = valid_steps_for_test(&json!([{"action": "press", "text": "Enter"}, {"action": "wait", "seconds": 90}])).unwrap();
    assert_eq!(steps[1]["seconds"], json!(MAX_STEP_SECONDS), "{steps:?}");
    let mut eleven = vec![json!({"action": "press", "text": "Enter"})];
    eleven.extend(std::iter::repeat(json!({"action": "wait", "seconds": 5})).take(10));
    let steps = valid_steps_for_test(&Value::Array(eleven)).unwrap();
    assert_eq!(steps.len(), 2, "{steps:?}");
    assert_eq!(steps[1]["seconds"], json!(MAX_STEP_SECONDS));
    let press = json!({"action": "press", "text": "Space"});
    assert_eq!(valid_steps_for_test(&Value::Array(vec![press; 14])), None);
    let why = refusal_for_test(&Value::Array(vec![json!({"action": "press", "text": "Space"}); 14]));
    assert!(why.contains("14") && why.contains(&MAX_STEPS.to_string()), "{why}");
    assert!(refusal_for_test(&json!([{"action": "type", "text": "x"}])).contains("target"));
    assert!(refusal_for_test(&json!([{"action": "swipe"}])).contains("swipe"));
}

// What the page draws (collaudo-unica, build d3769b0d, 2026-11-25): a football game called
// ctx.scale(2,2) on an 800x500 world in an 800x500 canvas, so only the top-left quarter of the
// pitch was ever visible. With one model loaded there is no vision model, and nothing in the check's
// text said so. The check now says what each canvas draws, in words a text-only model can read.

const QUARTER_PITCH: &str = "<!doctype html><title>Calcio</title><canvas id=campo width=800 height=500></canvas>\
    <script>const c=document.getElementById('campo'),x=c.getContext('2d');function f(){x.setTransform(1,0,0,1,0,0);x.scale(2,2);\
    x.fillStyle='#1b7a2e';x.fillRect(0,0,800,500);x.strokeStyle='#fff';x.strokeRect(20,20,760,460);\
    x.beginPath();x.arc(400,250,60,0,7);x.stroke();x.fillStyle='#d22';x.fillRect(700,240,16,16);x.fillRect(760,200,10,100);\
    x.fillStyle='#22d';x.fillRect(100,240,16,16);requestAnimationFrame(f)}requestAnimationFrame(f)</script>";

fn drawing_words(result: &Value) -> String {
    result["seen"].as_array().map(|rows| rows.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n")).unwrap_or_default()
}

#[test]
fn a_scene_drawn_at_twice_the_canvas_size_says_what_falls_outside() {
    let temp = Temp::new();
    std::fs::write(temp.0.join("index.html"), QUARTER_PITCH).unwrap();
    let Some(mut ws) = open(&temp.0) else { return };
    let result = ws.check_web("", &json!([]), None).unwrap();
    assert_eq!(result["ok"], json!(true), "a fact, never a refusal: {result}");
    let row = &result["drawing"][0];
    assert_eq!(row["size"], json!([800, 500]), "{result}");
    assert_eq!(row["context"], json!("2d"), "{result}");
    let bounds: Vec<f64> = row["drawn_bounds"].as_array().map(|b| b.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
    assert_eq!(bounds.len(), 4, "{result}");
    assert!(bounds[0] <= 1.0 && bounds[1] <= 1.0 && bounds[2] >= 1590.0 && bounds[3] >= 990.0, "drawing reaches 1600x1000: {bounds:?}");
    // The red player and the right goal are wholly beyond the canvas edge: two calls of each frame.
    assert!(row["calls_outside"].as_u64().unwrap_or(0) > 0 && row["calls"].as_u64().unwrap_or(0) > row["calls_outside"].as_u64().unwrap_or(0), "{row}");
    let words = drawing_words(&result);
    assert!(words.contains("800x500") && words.contains("1600") && words.contains("1000") && words.contains("not visible"), "{words}");
}

#[test]
fn a_scene_drawn_inside_its_canvas_reports_no_overflow_and_where_the_paint_is() {
    let temp = Temp::new();
    let page = "<!doctype html><title>Quadro</title><canvas id=q width=400 height=300></canvas><canvas id=vuoto width=200 height=100></canvas>\
        <canvas id=mai width=50 height=50></canvas>\
        <script>const x=q.getContext('2d');x.fillStyle='#c00';x.fillRect(50,60,100,90);vuoto.getContext('2d');</script>";
    std::fs::write(temp.0.join("index.html"), page).unwrap();
    let Some(mut ws) = open(&temp.0) else { return };
    let result = ws.check_web("", &json!([]), None).unwrap();
    let rows = result["drawing"].as_array().cloned().unwrap_or_default();
    assert_eq!(rows.len(), 3, "{result}");
    assert_eq!(rows[0]["calls_outside"], json!(0), "{result}");
    let share = rows[0]["one_colour_share"].as_f64().unwrap_or(0.0);
    assert!((share - 0.925).abs() < 0.02, "9000 of 120000 pixels are painted: {share}");
    let painted: Vec<f64> = rows[0]["painted_bounds"].as_array().map(|b| b.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
    assert!(painted.len() == 4 && (painted[0] - 50.0).abs() <= 4.0 && (painted[1] - 60.0).abs() <= 4.0 && (painted[2] - 150.0).abs() <= 4.0 && (painted[3] - 150.0).abs() <= 4.0, "{painted:?}");
    assert_eq!(rows[1]["blank"], json!(true), "a context and no drawing: {result}");
    assert_eq!(rows[2]["context"], json!("none"), "{result}");
    let words = drawing_words(&result);
    assert!(!words.contains("not visible"), "nothing overflows: {words}");
    assert!(words.contains("canvas 2") && words.contains("blank"), "{words}");
    assert!(words.contains("canvas 3") && words.contains("never"), "{words}");
}

#[test]
fn a_canvas_and_a_control_outside_the_window_are_named() {
    let temp = Temp::new();
    // The check's window is 1024x768: the canvas starts 400 px to the right of it, the button is
    // pushed off the left edge where no scrolling reaches it.
    let page = "<!doctype html><title>Fuori</title><body style='margin:0'><canvas id=g width=600 height=300 style='position:absolute;left:1424px;top:0'></canvas>\
        <button style='position:absolute;left:-400px;top:10px'>Nascosto</button><button>Visibile</button>\
        <script>const x=g.getContext('2d');x.fillRect(0,0,600,300)</script>";
    std::fs::write(temp.0.join("index.html"), page).unwrap();
    let Some(mut ws) = open(&temp.0) else { return };
    let result = ws.check_web("", &json!([]), None).unwrap();
    assert_eq!(result["drawing"][0]["in_window"].as_f64(), Some(0.0), "{result}");
    let words = drawing_words(&result);
    assert!(words.contains("canvas 1") && words.contains("outside the 1024x768 window"), "{words}");
    assert!(words.contains("Nascosto") && !words.contains("Visibile"), "{words}");
}

#[test]
fn a_canvas_whose_pixels_cannot_be_read_is_not_called_blank() {
    let temp = Temp::new();
    let page = "<!doctype html><title>GL</title><canvas id=g width=300 height=200></canvas>\
        <script>const gl=g.getContext('webgl');if(gl){gl.clearColor(0,0,0,1);gl.clear(gl.COLOR_BUFFER_BIT)}</script>";
    std::fs::write(temp.0.join("index.html"), page).unwrap();
    let Some(mut ws) = open(&temp.0) else { return };
    let result = ws.check_web("", &json!([]), None).unwrap();
    let row = &result["drawing"][0];
    if row["context"] == json!("none") {
        eprintln!("SKIPPED: no WebGL in this WebKit");
        return;
    }
    assert!(row["blank"].is_null(), "a WebGL buffer read after its frame says nothing: {row}");
    assert!(drawing_words(&result).contains("could not be read"), "{result}");
}

/// Review 2026-11-29: check_web served only the project's files, and the job refused it while a
/// background command ran, so the page of a server the job itself started (Flask, Express, http.server)
/// could not be checked. With a http://127.0.0.1:PORT/ path on one of the background command's leased
/// ports the host's browser opens that page where it is, while the command runs, and drives it; a port
/// that is not the background command's is refused, and so is any while no background command runs.
#[test]
fn a_page_served_by_the_background_command_is_checked_on_its_leased_port() {
    let temp = Temp::new();
    let Some(mut ws) = open(&temp.0) else { return };
    std::fs::write(
        temp.0.join("serve.py"),
        "import http.server, os\nport = int(os.environ['EARENDEL_TEST_PORTS'].split(',')[0])\n\
         PAGE = b'<!doctype html><title>Server</title><p id=o>Clic: 0</p><button onclick=\"o.textContent=\\'Clic: 1\\'\">Aggiungi</button>'\n\
         class H(http.server.BaseHTTPRequestHandler):\n    def do_GET(self):\n        self.send_response(200); self.send_header('Content-Type', 'text/html'); self.end_headers(); self.wfile.write(PAGE)\n    def log_message(self, *a):\n        pass\n\
         server = http.server.HTTPServer(('127.0.0.1', port), H)\nprint('listening', port, flush=True)\nserver.serve_forever()\n",
    )
    .unwrap();
    let before = ws.check_web("http://127.0.0.1:8000/", &json!([]), None).unwrap();
    assert_eq!(before["reason"], json!("not_a_leased_port"), "no background command: {before}");
    let live = std::sync::Arc::new(std::sync::Mutex::new(crate::exec::Live::default()));
    let cancel = crate::exec::Event::new();
    let mut runner = ws.command_runner(live.clone());
    let stop = cancel.clone();
    let thread = std::thread::spawn(move || runner.run_shell(Some("python3 serve.py"), Some(&stop), 120.0, &crate::runs::Input::None).unwrap());
    let started = std::time::Instant::now();
    while !live.lock().unwrap().since(0).0.contains("listening") && started.elapsed() < std::time::Duration::from_secs(30) {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let port = ws.state().background_ports().expect("the background command's ports")[0];
    let result = ws.check_web(&format!("http://127.0.0.1:{port}/"), &json!([step("click", "Aggiungi", "")]), None).unwrap();
    let foreign = ws.check_web("http://127.0.0.1:9/", &json!([]), None).unwrap();
    cancel.set();
    let _ = thread.join();
    assert_eq!(result["ok"], json!(true), "{result}");
    assert!(page_text(&result).contains("Clic: 1"), "{result}");
    assert_eq!(result["status"], json!(200), "{result}");
    assert_eq!(result["screenshot"], json!(format!("{WEB_CHECK_DIR}/screenshot.png")), "{result}");
    assert_eq!(foreign["reason"], json!("not_a_leased_port"), "{foreign}");
    assert!(foreign["detail"].as_str().unwrap().contains(&port.to_string()), "{foreign}");
}

#[test]
fn only_a_loopback_address_with_a_port_is_a_served_page() {
    assert_eq!(loopback_port("http://127.0.0.1:40001/"), Some(40001));
    assert_eq!(loopback_port("http://localhost:3000/app?x=1"), Some(3000));
    assert_eq!(loopback_port("http://127.0.0.1:40001"), Some(40001));
    assert_eq!(loopback_port("index.html"), None);
    assert_eq!(loopback_port("http://example.com:80/"), None);
    assert_eq!(loopback_port("https://127.0.0.1:443/"), None);
    assert_eq!(loopback_port("http://127.0.0.1/"), None);
}

#[test]
fn page_facts_measure_the_viewport_and_printed_tail() {
    let temp = Temp::new();
    let Some(mut ws) = open(&temp.0) else { return };
    for (html, flat) in [
        ("<style>body{background:#111}</style><canvas></canvas>", true),
        ("<style>body{background:#111;color:white}</style>.", false),
        ("<canvas id=c></canvas><script>c.getContext('2d').fillRect(2,2,4,4)</script>", false),
    ] {
        std::fs::write(temp.0.join("index.html"), html).unwrap();
        let result = ws.check_web("", &json!([]), None).unwrap();
        assert_eq!(result["flat_colour"], json!(flat), "{result}");
    }
    std::fs::write(temp.0.join("index.html"), "<style>@media print {footer{break-before:page}}</style><main>CV</main><footer>Page two</footer><script>console.error('fixture error');fetch('missing.json');const xhr=new XMLHttpRequest();xhr.open('GET','missing.csv');xhr.send()</script>").unwrap();
    let result = ws.check_web("", &json!([]), None).unwrap();
    assert_eq!(result["print"]["pages"], 2, "{result}");
    assert_eq!(result["print"]["last_nearly_empty"], true, "{result}");
    assert!(result["console"].to_string().contains("fixture error"), "{result}");
    assert!(result["missing"].to_string().contains("missing.json"), "{result}");
    assert!(result["console"].to_string().contains("404 missing.json"), "{result}");
    assert!(result["console"].to_string().contains("404 missing.csv"), "{result}");

    // A print request also checks a page whose author omitted print CSS.
    std::fs::write(temp.0.join("index.html"), "<div>Another line on the page.</div>".repeat(30)).unwrap();
    let result = ws.check_web_with_print("", &json!([]), None, true).unwrap();
    assert_eq!(result["print"]["pages"], 1, "{result}");
    assert_eq!(result["print"]["last_nearly_empty"], false, "{result}");
}

/// `reload` loads the page again as a person would press ⌘R: what the page keeps (localStorage) is
/// still there, what it held only in memory is gone, and the step reports the page text after it.
#[test]
fn a_reload_keeps_what_the_page_stored_and_drops_what_it_held_in_memory() {
    let temp = Temp::new();
    std::fs::write(temp.0.join("index.html"), "<!doctype html><button id=d>Dark theme</button><button id=c>Count</button><p id=t></p><p id=n></p>\
<script>let n = 0; const show = () => { t.textContent = 'Theme: ' + (localStorage.getItem('theme') || 'light'); n_.textContent = 'Clicks: ' + n; };\
const n_ = document.getElementById('n'); d.onclick = () => { localStorage.setItem('theme', 'dark'); show(); }; c.onclick = () => { n++; show(); }; show();</script>").unwrap();
    let Some(mut ws) = open(&temp.0) else { return };
    let steps = json!([step("click", "Dark theme", ""), step("click", "Count", ""), step("reload", "", "")]);
    let result = ws.check_web("", &steps, None).unwrap();
    assert_eq!(result["ok"], json!(true), "{result}");
    let rows = result["steps"].as_array().unwrap();
    assert!(rows[1]["page_text"].as_str().unwrap().contains("Clicks: 1"), "{result}");
    let after = rows[2]["page_text"].as_str().unwrap();
    assert!(after.contains("Theme: dark"), "the stored choice survives the reload: {result}");
    assert!(after.contains("Clicks: 0"), "what was only in memory is gone, so it really reloaded: {result}");
}

#[test]
fn modern_three_exposes_orbit_controls_and_the_chosen_renderer_offline() {
    let temp = Temp::new();
    let Some(mut ws) = open(&temp.0) else { return };
    for (script, api) in [("three.min.js", "THREE.WebGLRenderer"), ("three.webgpu.min.js", "(THREE.TSL.vec3 && THREE.WebGPURenderer)")] {
        let page = format!(r#"<!doctype html><title>loading</title><script src="vendor/three-r187/{script}"></script><script>document.title = THREE.REVISION + typeof THREE.OrbitControls + typeof {api}</script>"#);
        ws.write_file("index.html", &page).unwrap();
        for round in ["before", "after"] {
            let result = ws.check_web("", &json!([]), None).unwrap();
            assert_eq!((result["ok"].clone(), result["title"].clone()), (json!(true), json!("187functionfunction")), "{script} {round}: {result}");
            ws.bring_libraries().unwrap();
        }
    }
}
