//! Offline replay against a dedicated, one-slot llama-server router. See docs/plans/earendel-070-local.md.
use earendel_engine::{
    http,
    slots::{SlotCache, Usage},
};
use serde_json::{json, Value};
use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let (args, growth) = match args.split_last() {
        Some((flag, args)) if flag == "--growing" => (args, Some(330)),
        Some((flag, args)) if flag == "--recent" => (args, Some(30)),
        _ => (args.as_slice(), None),
    };
    let [port, model, dir, picture] = args else {
        return Err(
            "expected port, router model id, empty slot directory and base64 PNG file [--growing|--recent]".into(),
        );
    };
    let port = port.parse()?;
    if std::fs::read_dir(dir)?.next().is_some() {
        return Err("use a fresh directory reserved for this replay".into());
    }
    let cache = SlotCache::new(dir.into(), 8 << 30, 4096);
    let png = std::fs::read_to_string(picture)?;
    let look = json!([{"role":"user","content":[
        {"type":"text","text":"Which shape is on the left and which on the right? Give their colors in one short sentence."},
        {"type":"image_url","image_url":{"url":format!("data:image/png;base64,{}",png.trim())}}]}]);
    let run = |phase: &str, messages: Value| -> Result<String, Box<dyn std::error::Error>> {
        let start = Instant::now();
        let mut req = json!({"model":model,"messages":messages,"stream":true,"stream_options":{"include_usage":true},
            "chat_template_kwargs":{"enable_thinking":false},"temperature":0,"seed":91,"max_tokens":40,"cache_prompt":true});
        let lease = cache.acquire_request(port, model, &req).ok_or("no lease")?;
        req["id_slot"] = json!(lease.slot.ok_or("no free slot")?);
        let acquired = start.elapsed();
        let mut stream = http::call(
            port,
            "POST",
            "/v1/chat/completions",
            Some(req.to_string().as_bytes()),
            None,
        )?;
        if stream.status != 200 {
            return Err(String::from_utf8_lossy(&stream.read_all()?)
                .to_string()
                .into());
        }
        let mut answer = String::new();
        let mut first = None;
        let mut usage = Usage::default();
        while let Some(line) = stream.line()? {
            let Some(data) = line.strip_prefix("data: ") else {
                continue;
            };
            if data == "[DONE]" {
                break;
            }
            let frame: Value = serde_json::from_str(data)?;
            usage = usage.merge(Usage::of(&frame));
            if let Some(text) = frame["choices"][0]["delta"]["content"]
                .as_str()
                .filter(|s| !s.is_empty())
            {
                first.get_or_insert(start.elapsed());
                answer.push_str(text);
            }
        }
        let miss = cache.release_with(port, model, &lease, usage);
        println!(
            "{}",
            json!({"phase":phase,"lease_ms":acquired.as_millis(),"ttft_ms":first.ok_or("no content")?.as_millis(),
            "total_ms":start.elapsed().as_millis(),"prompt":usage.prompt,"cached":usage.cached,"answer":answer,"action":lease.note,"miss":miss})
        );
        Ok(lease.key)
    };
    run("warm", json!([{"role":"user","content":"Say OK."}]))?;
    let chat = |prefix: &str, rows: usize, suffix: &str| {
        let data = (0..rows)
            .map(|i| format!("{prefix} item {i}: checked and retained.\n"))
            .collect::<String>();
        json!([{"role":"system","content":"Return only the code requested in the last line."},
            {"role":"user","content":"Check this inventory."},{"role":"assistant","content":data},
            {"role":"user","content":format!("Return code {suffix}.")}])
    };
    if let Some(age) = growth {
        // Same actor, image, history and requests. Age only this replay's sidecar
        // to exercise the two sides of the early refresh window without sleeping.
        let mut history = chat("Original", 600, "ALPHA");
        let key = run("initial", history.clone())?;
        for (index, label) in ["BETA", "GAMMA", "DELTA"].into_iter().enumerate() {
            if index == 2 {
                let marks = std::path::Path::new(dir)
                    .join(SlotCache::file_name(model, &key))
                    .with_extension("marks");
                std::fs::File::open(marks)?.set_modified(
                    std::time::SystemTime::now() - std::time::Duration::from_secs(age),
                )?;
            }
            run(&format!("look{}", index + 1), look.clone())?;
            let addition = chat(label, if index < 2 { 255 } else { 1 }, label);
            history
                .as_array_mut()
                .unwrap()
                .extend_from_slice(&addition.as_array().unwrap()[2..]);
            run(label, history.clone())?;
        }
        return Ok(());
    }
    run("long", chat("Original", 1200, "ALPHA"))?;
    run("look1", look.clone())?;
    run("compacted", chat("Condensed", 620, "BETA"))?;
    for (phase, code) in [("look2", "GAMMA"), ("look3", "DELTA"), ("look4", "EPSILON")] {
        run(phase, look.clone())?;
        run(code, chat("Condensed", 620, code))?;
    }
    Ok(())
}
