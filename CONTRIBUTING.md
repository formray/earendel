# Contributing

Earendel is an agent harness for the Mac, in alpha, made by a very small team. Reports of what does not work are the most useful
contribution today.

## Reporting a problem

Open an issue with: what you asked Arc, what you got, what you expected, the Earendel version
(Earendel › About), your Mac (chip and memory), the selected role and the actual model name. Include the build revision if known, the terminal level for a job, and how you opened or exercised the delivered file. For a follow-up, include the original request and whether the change reached the same project.
For a project job, check its [action journal](host/crates/job/src/journal.rs) under `.earendel/journal/`. Review any excerpt for personal content before sharing it. For a security issue, follow the [private reporting guidance](SECURITY.md).

## Changing the code

- Read [AGENTS.md](AGENTS.md) first: it is the operating manual for people and for AI sessions
  alike (branches, tests first, how results are verified).
- The [host](host/) is Rust and the [native app](packaging/) is Swift. The [check script](scripts/check.sh) requires Cargo, Python 3.11 or later and Node 22 or later.
- A bug fix starts with a test that fails. A change in how jobs behave is tried in the real app,
  with a request that was not used to write the change.
- Conventional commits (`feat:`, `fix:`, `docs:`, `test:`, `refactor:`, `chore:`), small pull
  requests, one subject each.
- By contributing you agree that your contribution is licensed under the
  [AGPL-3.0](LICENSE), like the rest of Earendel.

## What we will not merge

Telemetry, anything that sends data out without the person turning it on, and changes that make
the host judge whether a result is right: Arc shows what ran, the person decides.
