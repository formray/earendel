**What changes and why**
One subject per pull request. Link the issue if there is one.

**How it was verified**
- Tests run (a bug fix starts with a test that fails without it):
- Tried in the real app, with a request that was not used to write the change, if it changes how jobs or the app behave:
- What you did not verify:

**Checklist**
- [ ] The title is a conventional commit (`feat:`, `fix:`, `docs:`, `test:`, `refactor:`, `chore:`).
- [ ] [`scripts/check.sh`](https://github.com/formray/earendel/blob/main/scripts/check.sh) is green.
- [ ] No telemetry, nothing that sends data out without the person turning it on.
- [ ] I agree that this contribution is licensed under the [AGPL-3.0](https://github.com/formray/earendel/blob/main/LICENSE), like the rest of Earendel.
