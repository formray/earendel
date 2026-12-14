//! `GET /jobs/{id}/commands` and `…/commands/{output_id}/output` (contract §4.5): the commands a job
//! ran and their saved output, on request rather than in the stream, read by the host's
//! [`crate::JobJournal`] from the job's journal.

use crate::api::{from_store, Reply};
use crate::model::{JobCommandOutput, JobCommands};
use crate::service::ChatService;
use crate::store;

/// The end of an output a client gets unless it asks for another length.
pub const TAIL: usize = 16 * 1024;
/// The most it may ask for (what a saved output keeps: its first 64 KB and last 192 KB).
pub const MAX_TAIL: usize = 256 * 1024;

impl ChatService {
    /// `output`: None for the list, Some((output id, tail)) for one output.
    pub(crate) fn job_commands(&self, job_id: &str, output: Option<(&str, Option<i64>)>) -> Reply {
        let job = match self.store_of_row("jobs", job_id).read(|c| store::get_job(c, job_id)) {
            Ok(job) => job,
            Err(e) => return from_store(e),
        };
        let Some(journal) = &self.0.config.job_journal else {
            return Reply::error(503, "unavailable", "this host does not read job journals");
        };
        let Some((output_id, tail)) = output else {
            return match journal.commands(&job) {
                Ok(commands) => Reply::json(200, &JobCommands { job_id: job.id, commands }),
                Err(why) => Reply::error(500, "io", &format!("the job's journal cannot be read: {why}")),
            };
        };
        let tail = match tail {
            None => TAIL,
            Some(n) if (1..=MAX_TAIL as i64).contains(&n) => n as usize,
            Some(_) => return Reply::error(400, "invalid", "tail is 1 to 262144 bytes"),
        };
        match journal.output(&job, output_id) {
            Ok(Some(bytes)) => Reply::json(200, &ending(output_id, &bytes, tail)),
            Ok(None) => Reply::error(404, "not_found", "no such saved output"),
            Err(why) => Reply::error(500, "io", &format!("the output cannot be read: {why}")),
        }
    }
}

/// The last `tail` bytes of `bytes`, from the first whole character.
fn ending(output_id: &str, bytes: &[u8], tail: usize) -> JobCommandOutput {
    let mut from = bytes.len().saturating_sub(tail);
    while from < bytes.len() && from > 0 && bytes[from] & 0b1100_0000 == 0b1000_0000 {
        from += 1;
    }
    JobCommandOutput {
        output_id: output_id.to_string(),
        text: String::from_utf8_lossy(&bytes[from..]).into_owned(),
        size: bytes.len() as i64,
        truncated: from > 0,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_ending_starts_on_a_whole_character() {
        let out = super::ending("j.1", "aàb".as_bytes(), 2);
        assert_eq!((out.text.as_str(), out.size, out.truncated), ("b", 4, true));
        let out = super::ending("j.1", b"abc", 10);
        assert_eq!((out.text.as_str(), out.truncated), ("abc", false));
    }
}
