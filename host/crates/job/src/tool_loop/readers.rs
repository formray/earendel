use super::*;
use super::commands::display_text;

/// The job retains the attachment contents in memory. Look up only the requested
/// record; other attachments can be large recordings.
fn attachment_data<'a>(inputs: &'a [Value], path: &str) -> Option<&'a Value> {
    inputs.iter().find_map(|item| {
        let fields = py::plain_dict(item)?;
        let data = fields.get("data")?;
        let file = fields.get("path").unwrap_or(&Value::Null);
        (display_text(file) == path).then_some(data)
    })
}

fn attachment_bytes(data: Value) -> Vec<u8> {
    match data {
        Value::String(text) => text.into_bytes(),
        legacy => py::bytes_of(&legacy).unwrap_or_else(|| py::str_of(&legacy).into_bytes()),
    }
}

impl Job {
    /// `view_image`: an image under build/, read by the job's own model with its projector (or, for a job on a
    /// cloud model, the local model the host chose). A failed look is a result the model reads, never the job's error.
    pub(super) async fn view_image(&self, h: &Host<'_>, path: &str, question: &str) -> JR<Value> {
        let lower = path.to_lowercase();
        if !crate::developer_checker::IMAGE_SUFFIXES.iter().any(|x| lower.ends_with(x)) {
            return Ok(Reason::NotAnImage.at_path(path, "Give a .png, .jpg, .jpeg, .gif, .webp, .bmp or .tif file."));
        }
        if !path.starts_with("build/") {
            return Ok(Reason::ImageOutsideBuild.at_path(path, "Only images under build/ can be viewed: write or copy the image there first."));
        }
        let Some(image) = h.workspace.read_output_bytes(path, dt::VIEW_IMAGE_BYTES + 1).ok().flatten() else {
            return Ok(Reason::FileMissing.at_path(path, "No such image under build/."));
        };
        if image.len() > dt::VIEW_IMAGE_BYTES {
            return Ok(Reason::ImageTooLarge.at_path(path, "The image is over 10 MB: save a smaller copy and view that."));
        }
        if !self.a().vision {
            return Ok(Reason::VisionUnavailable.at_path(path, VISION_INSTEAD));
        }
        if self.with_state(|st| st.tl.vision_down) {
            return Ok(Reason::VisionUnavailable.at_path(path, VISION_INSTEAD));
        }
        let asked = if question.trim().is_empty() { dt::VIEW_IMAGE_DEFAULT_QUESTION } else { question.trim() };
        let prompt = dt::VIEW_IMAGE_PROMPT.replace("{question}", text::head(asked, 500));
        // The exact text, by macOS Vision's OCR (docs/design/file-readers.md): a vision model's copy
        // of a figure or a code can be off by a character.
        // It runs beside the model's look, not before it: Vision's first call compiles its model (live rc.20,
        // 2026-12-11: 45 of a view_image's 49.5 s went to the OCR before the model was asked).
        let bytes = image.clone();
        let ocr_task = tokio::task::spawn_blocking(move || earendel_media::ocr_image_bytes(&bytes));
        let model = self.a().vision_model.unwrap_or_else(|| self.with_state(|st| py::str_of(&st.model)));
        let num_ctx = self.with_state(|st| st.tl.cfg.num_ctx_for(&model));
        let seen = crate::developer_checker::Vision::see(&CheckerVision { h, model, num_ctx }, prompt, image).await;
        let ocr = ocr_task.await.ok().and_then(Result::ok).filter(|t| !t.trim().is_empty());
        let with_ocr = |mut out: Value| {
            if let Some(text) = &ocr {
                out["text"] = s(text::head(text, 6_000));
            }
            out
        };
        match seen {
            Ok(seen) => Ok(with_ocr(Value::from_iter([("ok", json!(true)), ("path", s(path)), ("saw", get(&seen, "saw").clone()), ("matches", get(&seen, "matches").clone())]))),
            Err(error) if error.is_exception() && !h.cancel.is_set() => {
                self.tl(|t| t.vision_down = true);
                Ok(with_ocr(Reason::VisionUnavailable.at_path(path, VISION_INSTEAD)))
            }
            Err(error) => Err(error),
        }
    }

    /// read_file on an audio or video file (docs/design/file-readers.md): its transcript with times
    /// (and a video's keyframes described), made once on this Mac by earendel-media off the job's
    /// loop, then read by page like a document.
    pub(super) async fn read_media(&self, h: &Host<'_>, path: &str, kind: earendel_media::Kind, page: &Value, listed: bool) -> JR<Value> {
        let start = if page.is_null() { Some(1) } else { text::strip(&display_text(page)).parse::<usize>().ok() };
        let Some(start) = start else { return Ok(Reason::InvalidPage.at_path(path, "page is a page number, such as \"2\".")) };
        let Some(file) = self.input_file(h, path, listed, earendel_media::cache_dir().join("inputs"))? else {
            return Ok(Reason::FileMissing.at_path(path, "No such file among the project's files or the person's files in build/in/."));
        };
        let key = format!("media:{}:{}", file.display(), std::fs::metadata(&file).map_or(0, |m| m.len()));
        let cached = self.with_state(|st| st.tl.documents.get(&key).cloned());
        let doc = match cached {
            Some(doc) => doc,
            None => {
                let name = path.rsplit('/').next().unwrap_or(path).to_string();
                // A video's keyframes are read by the model view_image asks (the job's own, 2026-12-11).
                let a = self.a();
                let seer = a.vision.then(|| a.vision_model.clone().unwrap_or_else(|| self.with_state(|st| py::str_of(&st.model))));
                let read = tokio::task::spawn_blocking(move || {
                    let engine = earendel_media::Engine { model: seer, ..earendel_media::Engine::default() };
                    let sight = (kind == earendel_media::Kind::Video).then_some(&engine as &dyn earendel_media::Sight);
                    let progress = |step: earendel_media::Step| eprintln!("[earendel-job] media {name}: {step:?}");
                    earendel_media::read_cached(&file, kind, &engine, sight, &progress).map(|r| r.text(&name))
                })
                .await
                .map_err(|e| JobError::raise("RuntimeError", e.to_string()))?;
                match read {
                    Ok(text) => {
                        let doc = earendel_documents::Document::from_text(earendel_documents::Kind::Recording, &text);
                        self.tl(|t| {
                            t.documents.insert(key.clone(), doc.clone());
                        });
                        doc
                    }
                    Err(reason) => return Ok(Reason::MediaUnreadable.at_path(path, &reason)),
                }
            }
        };
        Ok(document_reply(path, "", &doc, start, self.with_state(|st| st.tl.cfg.num_ctx_for(&display_text(&st.model)))))
    }

    /// A recording's transcript as read_media keeps it after a first read (tests: no speech model).
    #[cfg(test)]
    pub(crate) fn cache_media_text(&self, h: &Host<'_>, path: &str, transcript: &str) {
        let listed = h.workspace.list_files().ok().is_some_and(|rows| rows.as_array().into_iter().flatten().any(|r| r["path"].as_str() == Some(path)));
        let file = self.input_file(h, path, listed, earendel_media::cache_dir().join("inputs")).ok().flatten().expect("an attached file");
        let key = format!("media:{}:{}", file.display(), std::fs::metadata(&file).map_or(0, |m| m.len()));
        let doc = earendel_documents::Document::from_text(earendel_documents::Kind::Recording, transcript);
        self.tl(|t| {
            t.documents.insert(key, doc);
        });
    }

    /// `query_table` (docs/design/big-tables.md): the card of a table the job can read, or one SQL
    /// query over it, by the host's DuckDB off the job's loop. A read_file request (None)
    /// also returns the complete rows of a small workbook when they fit.
    pub(super) async fn query_table(&self, h: &Host<'_>, path: &str, listed: bool, query: Option<(String, String)>) -> JR<Value> {
        if !earendel_tables::is_table(path) {
            return Ok(Reason::NotATable.at_path(path, "Give a .csv, .tsv, .txt, .xlsx, .xlsm, .xls, .ods, .xml, .json, .jsonl, .parquet or SQLite (.sqlite, .db) file."));
        }
        let Some(file) = self.table_file(h, path, listed)? else {
            return Ok(Reason::FileMissing.at_path(path, "No such table among the project's files or the person's files in build/in/."));
        };
        let read_file = query.is_none();
        let mut out = tokio::task::spawn_blocking(move || {
            let tables = earendel_tables::Tables::shared();
            if let Some((sql, limit)) = query {
                if !sql.trim().is_empty() {
                    return tables.query(&file, sql.trim(), limit.trim().parse::<usize>().ok());
                }
            }
            let card = tables.card(&file);
            if card["ok"] != json!(true) {
                return card;
            }
            let mut out = json!({"ok": true, "card": earendel_tables::card_text(&card)});
            if read_file {
                if let Some(sheets) = tables.small_workbook_rows(&file) {
                    out["worksheets"] = sheets;
                }
            }
            out
        })
        .await
        .map_err(|e| JobError::raise("RuntimeError", e.to_string()))?;
        out["path"] = s(path);
        if read_file && out["ok"] == true {
            let guidance = if out.get("worksheets").is_some() {
                "Use the complete rows in worksheets for every relevant sheet."
            } else {
                "Query every relevant table or sheet before using its data."
            };
            out["detail"] = s(&format!(
                "The card shows sample rows. {guidance} Use query_table with path {} and a SQL SELECT for exact results.",
                json!(path)
            ));
        }
        Ok(out)
    }

    /// The file behind a table path: one of the person's files in build/in/ (its bytes, written once
    /// to the tables cache by their hash, also when kept in memory only), or a file in the project
    /// folder that the job lists or wrote under build/; never outside the project.
    fn table_file(&self, h: &Host<'_>, path: &str, listed: bool) -> JR<Option<std::path::PathBuf>> {
        self.input_file(h, path, listed, earendel_tables::Tables::shared().cache_dir().join("inputs"))
    }

    /// [`Self::table_file`] for any file a host engine reads by path, with the person's files
    /// written once under `dir`.
    fn input_file(&self, h: &Host<'_>, path: &str, listed: bool, dir: std::path::PathBuf) -> JR<Option<std::path::PathBuf>> {
        if let Some(data) = self.with_state(|st| attachment_data(&st.tl.inputs, path).cloned()) {
            let bytes = attachment_bytes(data);
            let name = path.rsplit('/').next().unwrap_or("input");
            let file = dir.join(format!("{}-{name}", &text::sha256_hex(&bytes)[..16]));
            if !file.is_file() && (std::fs::create_dir_all(&dir).is_err() || std::fs::write(&file, &bytes).is_err()) {
                return Ok(None);
            }
            return Ok(Some(file));
        }
        let relative = std::path::Path::new(path);
        let plain = relative.components().all(|c| matches!(c, std::path::Component::Normal(_)));
        if !plain || !(listed || path.starts_with("build/")) {
            return Ok(None);
        }
        let Some(root) = h.workspace.root()? else { return Ok(None) };
        let (Ok(root), Ok(file)) = (std::fs::canonicalize(&root), std::fs::canonicalize(std::path::Path::new(&root).join(relative))) else {
            return Ok(None);
        };
        Ok((file.starts_with(&root) && file.is_file()).then_some(file))
    }
}


#[cfg(test)]
mod attachment_tests {
    use super::*;
    use earendel_core::developer_context::pyobj::PY;

    #[test]
    fn attachment_lookup_keeps_first_readable_record_and_legacy_bytes() {
        let inputs = [
            json!({"path":"track.wav","skipped":"unreadable"}),
            json!({(PY):"dict","path":"track.wav","data":"tagged record"}),
            json!({"path":"track.wav","data":{(PY):"bytes","hex":"00ff41"}}),
            json!({"path":"track.wav","data":"duplicate"}),
            json!({"path":42,"data":"città"}),
            json!({"data":null}),
        ];
        assert_eq!(attachment_bytes(attachment_data(&inputs, "track.wav").unwrap().clone()), [0, 255, 65]);
        assert_eq!(attachment_bytes(attachment_data(&inputs, "42").unwrap().clone()), "città".as_bytes());
        assert_eq!(attachment_data(&inputs, "None"), Some(&Value::Null));
        assert_eq!(attachment_data(&inputs, "missing"), None);
    }
}
