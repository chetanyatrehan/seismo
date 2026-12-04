## What and why

<!-- One or two sentences. Link the issue if there is one: Closes #123 -->

## Checklist

- [ ] `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass
- [ ] Added or updated tests for the change
- [ ] Every new `unsafe` block has a `// SAFETY:` comment
- [ ] No network code, and any new dependency is explained (downloads, last release, maintainers) and at least 14 days old
- [ ] Added an entry under "Unreleased" in CHANGELOG.md if users will notice the change
