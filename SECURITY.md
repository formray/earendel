# Security

Report issues that expose a person's data, bypass a chosen restriction, or let a model, web page or file perform an action outside its granted access.

## Reporting

Use the repository's private vulnerability reporting option when available. Include the Earendel and macOS versions, the relevant settings, the expected boundary and what you observed. Remove credentials, personal files and conversation content from supporting material.

## Expected boundaries

- The default terminal level, Open, executes commands with the account's permissions. It uses the Mac’s shell environment, PATH and network. A command can read personal folders or write outside the project. Project review and undo cover recorded changes within the project. In Settings › Security, choose Protected for a fenced terminal, or Ask to approve individual commands that need Open access. Protected allows selected resources, tool folders and package services. [Terminal implementation](host/crates/sandbox/src/terminal.rs)
- Each Open terminal command and check receives a fresh private temporary directory through `TMPDIR`, `TMP` and `TEMP`. Keep files needed across commands in the project. On macOS, the command and its children cannot directly remove or overwrite existing entries in the shared `/tmp` and `/var/tmp` trees outside the project. This limited protection still allows new files and leaves ordinary access elsewhere unchanged. [Execution policy](host/crates/sandbox/src/exec.rs)
- Cloud inference requires an authorized Earendel request and an enabled provider. Metered providers have a daily budget. The ChatGPT subscription path uses the plan's own limits. [Engine gate](host/crates/engine/src/cloud/) · [Inference dispatch](host/crates/engine/src/facade.rs)
- The bundled package mirror and embedded model catalog use pinned sources and integrity checks. Programs running in an open terminal can access other sources according to the account's permissions. [Mirror](host/crates/engine/src/mirror.rs) · [Model catalog](host/crates/engine/src/catalog.rs)
- External clients require local pairing for access to the app's tools. The app can revoke an approved client. [External clients](docs/external-clients.md)
