//! The refusals of the job's tools, in one table (docs/refactor/PLAN.md R1).
//!
//! A refused tool call answers `{"ok": false, "reason": <reason>, ...}`; the model reads the reason
//! and must be able to act on it. Each row below says what triggers the refusal, what bounds its
//! repetition (a refusal the model cannot act on must end, collaudo-f72833bb 2026-11-26: twelve
//! `edit_required` in a row), and the way out the result names. [`Reason::as_str`] is the exact
//! string the model has always read: changing one changes what the model sees.
//!
//! The job also records stable stop reasons in its history. Errors supplied by a service are
//! returned to the caller with the service's original text and fields.

use serde_json::Value;

// Keep each variant, its stable spelling and its documentation in one row.
macro_rules! reasons {
    ($( $(#[$doc:meta])* $variant:ident => $name:literal, )+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Reason {
            $( $(#[$doc])* $variant, )+
        }

        impl Reason {
            pub const ALL: [Reason; [$($name),+].len()] = [$(Self::$variant),+];

            /// The `"reason"` the model reads.
            pub const fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $name,)+ }
            }
        }
    };
}

reasons! {
    /// `read_file` of an attached binary file. Not bounded: every call answers the same; the detail
    /// says read_file returns text.
    BinaryFile => "binary_file",
    /// `read_file` with a `page` that is not a page number. Not bounded; the detail gives an example.
    InvalidPage => "invalid_page",
    /// `read_file` of an attached document the reader could not read; the detail is the reader's error.
    DocumentUnreadable => "document_unreadable",
    /// A path that is not one of the project's files: `read_file` (neither a project file nor an
    /// attached one), `delete_file`, a command's `input` (which may also be a text file under
    /// build/). Not bounded: the result lists `files`, the way out.
    FileMissing => "file_missing",
    /// `apply_edit` or `notebook_edit` of a file that does not exist; the result lists `files`.
    EditFileMissing => "edit_file_missing",
    /// `write_file` with the file's current content, or `apply_edit` with `old == new`. Not bounded:
    /// nothing changes either way.
    NoChange => "no_change",
    /// Content holding the history's «[N bytes elided]» marker, which is never file content
    /// (2026-10-20). Not bounded; the detail says to read the file and write the real content.
    PlaceholderContent => "placeholder_content",
    /// `notebook_edit` of a file that is not `.ipynb`; the detail names apply_edit.
    NotANotebook => "not_a_notebook",
    /// A whole rewrite of an existing file that should be an `apply_edit`
    /// (`tool_loop::EDIT_REQUIRED_LINES` and more). Bounded per file: refused at most
    /// `tool_loop::LONG_REWRITE_REFUSALS` times above `tool_loop::LONG_REWRITE_BYTES`,
    /// `tool_loop::SHORT_REWRITE_REFUSALS` below, then the rewrite is taken.
    EditRequired => "edit_required",
    /// A second implementation of a delivered page in another file. Once per path
    /// (`second_refused`); the next write of that path is taken, with a note in the delivery.
    SecondImplementation => "second_implementation",
    /// `delete_file` of a file the delivery's example run needs. Once per file (`kept_examples`);
    /// the second call deletes it.
    FileOfTheShownRun => "file_of_the_shown_run",
    /// `delete_file` of the host's support file. Every time: the file is the host's.
    ReadOnlyHostSupport => "read_only_host_support",
    /// A tool that changes files (or `delegate`) while the request only asks to run and report. The
    /// first guarded call while the request is run-only; a second lifts the hint. The detail is `developer_tools::RUN_ONLY_REFUSAL`.
    RunOnly => "run_only",
    /// A call identical to an earlier one with no file changed since. Every repeat until a file
    /// changes; the result carries the earlier output (`earlier`) and says to change the code or do
    /// something different.
    RepeatedCall => "repeated_call",
    /// A run tool while a background command runs: only `run_command` may run beside it. Until the
    /// command ends; the detail names `command_status` and its `stop`.
    BackgroundRunning => "background_running",
    /// `on` other than `current` or `previous`; the result lists `allowed`.
    InvalidOn => "invalid_on",
    /// A `run_check` profile that is neither in `developer_tools::TOOL_PROFILES` nor a step of the
    /// imported project's recipe; the result lists `allowed`.
    UnsupportedProfile => "unsupported_profile",
    /// `on=previous` for a build, or for a run of build/app (built from the current files).
    PreviousOnlyForTestsAndCommands => "previous_only_for_tests_and_commands",
    /// A tool the job does not offer; the result lists `tools`.
    UnknownTool => "unknown_tool",
    /// A call beyond `max_calls_per_turn` in one turn, or after `finish`; the detail gives the limit.
    NotExecuted => "not_executed",
    /// `observe_app` with `seconds` that is not a number.
    InvalidSeconds => "invalid_seconds",
    /// An empty command, one holding a NUL, or one that does not split into arguments.
    InvalidCommand => "invalid_command",
    /// `stdin` that is not a string.
    InvalidCommandInput => "invalid_command_input",
    /// `command_status` of an id that is not a background command; the result lists `running`.
    UnknownCommandId => "unknown_command_id",
    /// `try_input_variants` with `how` other than `file` or `stdin`; the result lists `allowed`.
    InvalidHow => "invalid_how",
    /// `try_input_variants` with `how=file` and the input path not an argument of the command; the
    /// detail says how.
    InputNotInCommand => "input_not_in_command",
    /// `try_input_variants` whose input file cannot be read.
    UnreadableInput => "unreadable_input",
    /// The suffix is unsupported by view_image. Use a supported image format.
    NotAnImage => "not_an_image",
    /// The image is outside build/. Copy or write it there before viewing.
    ImageOutsideBuild => "image_outside_build",
    /// The image exceeds VIEW_IMAGE_BYTES. View a smaller copy.
    ImageTooLarge => "image_too_large",
    /// Vision is absent or failed for this job. The detail names alternative checks.
    VisionUnavailable => "vision_unavailable",
    /// Reading a recording failed. The detail gives the reader’s error.
    MediaUnreadable => "media_unreadable",
    /// The suffix is unsupported by query_table. The detail lists supported formats.
    NotATable => "not_a_table",
    /// The job has already shown PER_JOB questions. Decide and explain the choice at finish.
    TooManyQuestions => "too_many_questions",
    /// A blank question or one over QUESTION_CHARS. Shorten it before retrying.
    InvalidQuestion => "invalid_question",
    /// Options must be strings. Supply a string list or delimited text.
    OptionsNotStrings => "options_not_strings",
    /// After trimming and deduplication, supply two or three distinct, nonempty options.
    TwoOrThreeOptions => "two_or_three_options",
    /// An option exceeds OPTION_CHARS. Shorten it before retrying.
    OptionTooLong => "option_too_long",
    /// Connector arguments must decode to one JSON object. Correct them before retrying.
    ArgumentsNotAnObject => "arguments_not_an_object",
    /// The job reached WRITES_PER_JOB. Finish and report remaining changes.
    TooManyWrites => "too_many_writes",
    /// The person declined the connector change or its approval expired. Report it.
    WriteDenied => "write_denied",
    /// The connector has no write implementation. No service data changes.
    WriteNotAllowed => "write_not_allowed",
    /// This job must preserve its original sources. Restore them or work with the existing files.
    SourcePreservationRequired => "source_preservation_required",
    /// The path exists but read_file cannot return it as source text. Read parts with a command.
    NotASource => "not_a_source",
    /// The submitted steps failed validation. Correct the detail returned by checked_plan.
    InvalidPlan => "invalid_plan",
    /// The requested skill is unavailable at this level. Pick from the returned list.
    UnknownSkill => "unknown_skill",
    /// A pending correction defers finish at most twice, while a turn remains. Apply the correction.
    PersonWrote => "person_wrote",
    /// A connector supplied the job’s data. Use that result for the task.
    WebAfterConnector => "web_after_connector",
    /// The job has no previous source snapshot to restore.
    NoPreviousSource => "no_previous_source",
    /// Restoring the previous source failed; record the failure in the job history.
    RestoreFailed => "restore_failed",
    /// The project has no page this tool can check. Run the program or its own checks.
    NotAWebPage => "not_a_web_page",
    /// This host has no window observer. Use the project’s launch command.
    ObservationUnavailable => "observation_unavailable",
    /// There is no window to observe. Use a command or project check.
    NotAWindowApp => "not_a_window_app",
    /// Install into the project environment selected by the terminal policy.
    PipInstallElsewhere => "pip_install_elsewhere",
    /// `run_command` with macOS's `open` (a page, a file, an app): the job never shows its work on the
    /// person's screen (rc.4, job e7e91c21). Not bounded: nothing runs; the detail names check_web and
    /// curl.
    OpensOnScreen => "opens_on_screen",
    /// Use the package tool at the fenced terminal level.
    UseInstallPackage => "use_install_package",
    /// The person explicitly required only Python's standard library. Use built-in modules and unittest.
    PythonStdlibOnly => "python_stdlib_only",
    /// The variant could not be written. The detail carries the underlying error.
    VariantsNotWritten => "variants_not_written",
    /// Finish needs source files. Repeated attempts are capped by SOURCE_REFUSALS.
    SourceCreationRequired => "source_creation_required",
    /// The requested file has not been produced. Run the program within the rework allowance.
    MediaFileRequired => "media_file_required",
    /// The requested media has identical bytes. Tell the model once, then allow finish.
    MediaUnchanged => "media_unchanged",
    /// A required host prerequisite failed; the result includes the underlying cause.
    HostPrerequisite => "host_prerequisite",
    /// The migration ended without verification. Preserve the observed migration outcome.
    MigrationNotVerified => "migration_not_verified",
    /// The brief needs more information from the person.
    NeedsClarification => "needs_clarification",
    /// The turn reached its time allowance. Record the limit in history.
    TurnTimeout => "turn_timeout",
    /// The generation exhausted its reasoning allowance. Record the event in history.
    ThinkingBudget => "thinking_budget",
    /// The tool call was cut off before execution.
    CutOff => "cut_off",
    /// OCR found no readable text in the attached image.
    NoImageText => "no_image_text",
    /// The attached image could not be read by OCR.
    ImageUnreadable => "image_unreadable",
    /// More than one static file could be checked. Supply the intended path.
    AmbiguousStaticFile => "ambiguous_static_file",
    /// The workspace cannot start a background command. Run it in the foreground.
    BackgroundUnavailable => "background_unavailable",
    /// Search is offline. The search result carries the detail.
    Offline => "offline",
    /// Web search failed. The search result carries the detail.
    SearchFailed => "search_failed",
    /// The program failed on its original input. Correct that run before varying the input.
    OriginalInputFailed => "original_input_failed",
    /// The program printed no comparable result. Produce output on the original input first.
    NoOutput => "no_output",
    /// The finish facts found no change to the original files.
    NoChanges => "no_changes",
    /// Delegation is disabled for this job. Continue in the current job.
    DelegateDisabled => "delegate_disabled",
    /// Choose one of the returned subagent kinds.
    UnknownKind => "unknown_kind",
    /// Supply a nonempty delegated task.
    EmptyTask => "empty_task",
    /// Shorten the delegated task to the returned character limit.
    TaskTooLong => "task_too_long",
    /// The job already used DELEGATIONS_PER_JOB. Continue without a helper.
    DelegationLimit => "delegation_limit",
    /// The helper stopped without a report. Its work is bounded by the helper budget.
    SubagentNoReport => "subagent_no_report",
    /// Use one of the tools offered to this helper.
    NotAllowedForSubagent => "not_allowed_for_subagent",
    /// The helper may run its command in the foreground.
    BackgroundNotForSubagent => "background_not_for_subagent",
    /// The helper report did not supply the required content.
    SubagentEmptyReport => "subagent_empty_report",
    /// A build part needs a list of files it may change.
    PartFilesRequired => "part_files_required",
    /// A build part may claim at most MAX_PART_FILES.
    PartTooLarge => "part_too_large",
    /// The named path cannot be assigned to a build part.
    PartPathNotAllowed => "part_path_not_allowed",
    /// Supply the check for this build part.
    PartCheckRequired => "part_check_required",
    /// Use a path within the files assigned to the part.
    OutsidePart => "outside_part",
    /// The part check failed; the return value contains its output.
    PartCheckFailed => "part_check_failed",
    /// A builder requires a project workspace that supports it.
    BuilderUnavailable => "builder_unavailable",
    /// A project file changed while the builder worked. Keep the project version.
    MergeConflict => "merge_conflict",
    /// The helper failed without providing a more specific reason.
    SubagentFailed => "subagent_failed",
    /// The person stopped the helper. Its work ends here.
    StoppedByPerson => "stopped_by_person",
    /// Specify a cell number.
    InvalidCell => "invalid_cell",
    /// Use code or markdown for the cell type.
    InvalidCellType => "invalid_cell_type",
    /// Use the operation-specific cell range in the detail.
    CellOutOfRange => "cell_out_of_range",
    /// Insert and replace require the complete cell source.
    SourceRequired => "source_required",
    /// Use replace, insert or delete.
    InvalidMode => "invalid_mode",
    /// Supply a JSON object of tool arguments.
    InvalidArguments => "invalid_arguments",
    /// Correct the unknown or missing argument names in the detail.
    ArgumentsMismatch => "arguments_mismatch",
    /// Supply strings for the named arguments.
    ArgumentsMustBeStrings => "arguments_must_be_strings",
    /// A flag is true or false and an enum argument one of its values; the detail names them.
    InvalidArgumentValue => "invalid_argument_value",
    /// The command was denied. Find an allowed alternative.
    CommandDenied => "command_denied",
    /// An ineligible rewrite was stopped before the engine generated the file.
    RewriteRefusedEarly => "rewrite_refused_early",
    /// The job exhausted its allowed correction attempts.
    CorrectionLimit => "correction_limit",
    /// The tool loop ended without a usable call.
    NoToolCalls => "no_tool_calls",
    /// The job reached its turn limit.
    TurnLimit => "turn_limit",
}

/// Fields follow the reason in the order the caller supplies them.
pub(crate) fn refusal<const N: usize>(code: &str, fields: [(&str, Value); N]) -> Value {
    let mut result = serde_json::json!({"ok": false, "reason": code});
    for (name, value) in fields {
        result[name] = value;
    }
    result
}

impl Reason {
    pub(crate) fn with_fields<const N: usize>(self, fields: [(&str, Value); N]) -> Value {
        refusal(self.as_str(), fields)
    }

    pub(crate) fn without_detail(self) -> Value {
        self.with_fields([])
    }

    pub(crate) fn with_detail(self, detail: &str) -> Value {
        self.with_fields([("detail", Value::from(detail))])
    }

    /// A reader's refusal, in the field order consumed by the model.
    pub(crate) fn at_path(self, path: &str, detail: &str) -> Value {
        self.with_fields([("path", Value::from(path)), ("detail", Value::from(detail))])
    }

    /// The reason as the JSON string a tool result carries.
    pub fn value(self) -> Value {
        Value::String(self.as_str().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// The strings are what the model has always read (tool_loop.rs before R1): none may change.
    #[test]
    fn reasons_keep_the_strings_the_model_reads() {
        let expected = [
            "binary_file", "invalid_page", "document_unreadable", "file_missing", "edit_file_missing",
            "no_change", "placeholder_content", "not_a_notebook", "edit_required", "second_implementation",
            "file_of_the_shown_run", "read_only_host_support", "run_only", "repeated_call",
            "background_running", "invalid_on", "unsupported_profile",
            "previous_only_for_tests_and_commands", "unknown_tool", "not_executed", "invalid_seconds",
            "invalid_command", "invalid_command_input", "unknown_command_id", "invalid_how",
            "input_not_in_command", "unreadable_input",
            "not_an_image", "image_outside_build", "image_too_large", "vision_unavailable",
            "media_unreadable", "not_a_table",
            "too_many_questions", "invalid_question", "options_not_strings", "two_or_three_options", "option_too_long",
            "arguments_not_an_object", "too_many_writes", "write_denied", "write_not_allowed",
            "source_preservation_required", "not_a_source", "invalid_plan", "unknown_skill",
            "person_wrote", "web_after_connector", "no_previous_source", "restore_failed",
            "not_a_web_page", "observation_unavailable", "not_a_window_app", "pip_install_elsewhere", "opens_on_screen",
            "use_install_package", "python_stdlib_only", "variants_not_written", "source_creation_required", "media_file_required",
            "media_unchanged", "host_prerequisite", "migration_not_verified", "needs_clarification",
            "turn_timeout", "thinking_budget", "cut_off", "no_image_text",
            "image_unreadable", "ambiguous_static_file", "background_unavailable", "offline",
            "search_failed", "original_input_failed", "no_output", "no_changes",
            "delegate_disabled", "unknown_kind", "empty_task", "task_too_long",
            "delegation_limit", "subagent_no_report", "not_allowed_for_subagent", "background_not_for_subagent",
            "subagent_empty_report", "part_files_required", "part_too_large", "part_path_not_allowed",
            "part_check_required", "outside_part", "part_check_failed", "builder_unavailable",
            "merge_conflict", "subagent_failed", "stopped_by_person", "invalid_cell",
            "invalid_cell_type", "cell_out_of_range", "source_required", "invalid_mode",
            "invalid_arguments", "arguments_mismatch", "arguments_must_be_strings", "invalid_argument_value", "command_denied",
            "rewrite_refused_early", "correction_limit", "no_tool_calls", "turn_limit",
        ];
        let got: Vec<&str> = Reason::ALL.iter().map(|r| r.as_str()).collect();
        assert_eq!(got, expected);
        assert_eq!(Reason::ALL.iter().map(|r| r.as_str()).collect::<BTreeSet<_>>().len(), Reason::ALL.len());
    }

    /// A result built with the table is byte-identical to the one built with the literal, key order
    /// included, for every reason.
    #[test]
    fn a_result_with_the_table_is_byte_identical() {
        use serde_json::json;
        for reason in Reason::ALL {
            let old = crate::jobs_py::dict(vec![("ok", json!(false)), ("reason", crate::jobs_py::s(reason.as_str())), ("path", json!("a.py"))]);
            let new = crate::jobs_py::dict(vec![("ok", json!(false)), ("reason", reason.value()), ("path", json!("a.py"))]);
            assert_eq!(serde_json::to_string(&old).unwrap(), serde_json::to_string(&new).unwrap(), "{reason:?}");
            let fields = reason.with_fields([("path", json!("a.py"))]);
            assert_eq!(fields.to_string(), old.to_string(), "{reason:?}");
        }
        let new = crate::jobs_py::dict(vec![("ok", json!(false)), ("reason", Reason::NoChange.value()), ("path", json!("a.py"))]);
        assert_eq!(serde_json::to_string(&new).unwrap(), r#"{"ok":false,"reason":"no_change","path":"a.py"}"#);
    }
}
