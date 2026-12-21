//! Word keeps both sides of text changes in the package. Expose only current
//! values and one indication of revisions, never the other text or its author.
use quick_xml::events::Event;

#[derive(Default)]
pub(super) struct WordView {
    pub changed: bool,
    pub notes: std::collections::HashSet<i32>,
}

#[derive(Default)]
pub(super) struct Changes {
    removed: usize,
    added: usize,
    in_row_properties: bool,
    revised_text: bool,
    // Row edits are markers in trPr, separate from the cells that follow.
    rows: Vec<Option<Edit>>,
}

#[derive(Clone, Copy)]
enum Edit { Insert, Delete }

impl Changes {
    fn enter(&mut self, edit: Edit) {
        match edit {
            Edit::Insert => self.added += 1,
            Edit::Delete => self.removed += 1,
        }
    }

    fn leave(&mut self, edit: Edit) {
        match edit {
            Edit::Insert => self.added = self.added.saturating_sub(1),
            Edit::Delete => self.removed = self.removed.saturating_sub(1),
        }
    }

    /// Keep processing markup inside deletions so nested edits cannot
    /// prematurely restore visibility. Formatting changes alone do not count.
    pub fn hidden(&mut self, event: &Event<'_>, view: &mut WordView) -> bool {
        let hidden = self.removed > 0;
        match event {
            Event::Start(e) | Event::Empty(e) => {
                let name = e.local_name();
                let open = matches!(event, Event::Start(_));
                match name.as_ref() {
                    b"tr" if open => self.rows.push(None),
                    b"trPr" if open => self.in_row_properties = true,
                    b"ins" | b"del" if self.in_row_properties => {
                        let edit = if name.as_ref() == b"del" { Edit::Delete } else { Edit::Insert };
                        if let Some(row @ None) = self.rows.last_mut() {
                            *row = Some(edit);
                            self.enter(edit);
                        }
                    }
                    b"del" | b"moveFrom" if open => self.enter(Edit::Delete),
                    b"ins" | b"moveTo" if open => self.enter(Edit::Insert),
                    b"t" | b"delText" if open => self.revised_text = hidden || self.added > 0,
                    _ => {}
                }
            }
            Event::End(e) => match e.local_name().as_ref() {
                b"tr" => if let Some(Some(edit)) = self.rows.pop() { self.leave(edit); },
                b"trPr" => self.in_row_properties = false,
                b"t" | b"delText" => self.revised_text = false,
                b"del" | b"moveFrom" if !self.in_row_properties => self.leave(Edit::Delete),
                b"ins" | b"moveTo" if !self.in_row_properties => self.leave(Edit::Insert),
                _ => {}
            },
            Event::Text(_) | Event::CData(_) | Event::GeneralRef(_) if self.revised_text => view.changed = true,
            _ => {}
        }
        hidden || self.removed > 0
    }
}
